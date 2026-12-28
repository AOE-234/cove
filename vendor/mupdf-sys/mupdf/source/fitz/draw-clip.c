/* Cove: many path clips, one inside another, in one mask.
 *
 * fz_draw_clip_path gives every clip a mask and a copy of what is below it, and
 * multiplies their coverages. That is right for a few. A page that never saves
 * its state between clips can nest thousands: the copies fill the memory, and
 * the edges that many clips share fade away.
 *
 * Here every pixel has 8 x 8 samples, one bit each, and a clip clears those
 * outside it. A row remembers which pixels have any samples left and which have
 * them all, so that a clip costs what its outline is long, not what it covers.
 * The paths are kept: when the last clip ends and something is painted after
 * that, the mask is made again from the others. */

#include "mupdf/fitz.h"

#include "draw-imp.h"

#include <limits.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

typedef struct
{
	int line; /* eighths of a pixel down */
	int x; /* and to the right: the first sample after the edge */
	int winding;
} clip_edge;

typedef struct
{
	int x0, x1; /* pixels with samples left */
	int full0, full1; /* and those with all, whose bits are not written */
} clip_row;

typedef struct
{
	fz_path *path;
	fz_matrix ctm;
	float flatness;
	int even_odd;
} clip_level;

/* The mask with only the first levels, to come back to. */
typedef struct
{
	uint64_t *bits;
	clip_row *rows;
	int levels;
} saved_clip;

/* Each is as large as the mask. With one, a page that ends its clips one by one
 * makes the mask from the beginning each time. */
#define MOST_SAVED 4

struct fz_deep_clip
{
	fz_rasterizer super; /* only to collect the edges of a path */
	clip_edge *edge, *sorted;
	int edges, edge_cap, sorted_cap;
	int *start; /* where the edges of each line begin in sorted */

	fz_irect bbox;
	int w, h;
	uint64_t *bits;
	clip_row *rows;

	clip_level *level;
	int levels, level_cap;
	int stale; /* the mask still has clips that have ended */

	int y0, y1; /* the rows whose edges are collected */
	int too_many; /* edges in them */

	saved_clip saved[MOST_SAVED]; /* from few levels to many */
	int saves; /* that still fit */
	int refreshed; /* the levels when the mask was last made again */
};

/* Collected at once for several rows: 48 MB. */
#define MAX_EDGES (4 << 20)

/* It takes about as long to copy a mask as to apply this many paths. */
#define LEVELS_TO_SAVE 8

static void
drop_deep_clip(fz_context *ctx, fz_rasterizer *rast)
{
	fz_deep_clip *clip = (fz_deep_clip *)rast;
	int i;

	while (clip->levels > 0)
		fz_drop_path(ctx, clip->level[--clip->levels].path);
	fz_free(ctx, clip->level);
	fz_free(ctx, clip->edge);
	fz_free(ctx, clip->sorted);
	fz_free(ctx, clip->start);
	fz_free(ctx, clip->bits);
	fz_free(ctx, clip->rows);
	for (i = 0; i < MOST_SAVED; i++)
	{
		fz_free(ctx, clip->saved[i].bits);
		fz_free(ctx, clip->saved[i].rows);
	}
	fz_free(ctx, clip);
}

static int
forget_edges(fz_context *ctx, fz_rasterizer *rast)
{
	((fz_deep_clip *)rast)->edges = 0;
	return 0;
}

/* The first of the samples, eighths of a pixel apart, that is not before v. */
static int
sample_from(double v, int low, int high)
{
	double s = ceil(v * 8 - 0.5);
	return !(s > low) ? low : s >= high ? high : (int)s; /* low if it is not a number */
}

static void
collect_edge(fz_context *ctx, fz_rasterizer *rast, float x0, float y0, float x1, float y1, int rev)
{
	fz_deep_clip *clip = (fz_deep_clip *)rast;
	fz_irect box = clip->bbox;
	int top = (box.y0 + clip->y0) * 8, bottom = (box.y0 + clip->y1) * 8;
	int line = sample_from(fz_min(y0, y1), top, bottom);
	int end = sample_from(fz_max(y0, y1), top, bottom);
	double slope;

	if (line >= end)
		return;
	slope = ((double)x1 - x0) / ((double)y1 - y0);

	if (clip->edge_cap - clip->edges < end - line)
	{
		int cap;
		if (clip->y1 - clip->y0 > 1 && clip->edges > MAX_EDGES)
		{
			clip->too_many = 1;
			return;
		}
		if (clip->edges > INT_MAX / 4)
			fz_throw(ctx, FZ_ERROR_LIMIT, "too many edges in clip path");
		cap = fz_maxi(clip->edge_cap * 2, clip->edges + end - line);
		clip->edge = fz_realloc_array(ctx, clip->edge, cap, clip_edge);
		clip->edge_cap = cap;
	}
	for (; line < end; line++)
	{
		clip_edge *e = &clip->edge[clip->edges++];
		e->line = line - top;
		e->x = sample_from(x0 + ((line + 0.5) / 8 - y0) * slope, box.x0 * 8, box.x1 * 8) - box.x0 * 8;
		e->winding = y0 < y1 ? 1 : -1;
	}
}

static void
collect_rect(fz_context *ctx, fz_rasterizer *rast, float x0, float y0, float x1, float y1)
{
	collect_edge(ctx, rast, x1, y0, x1, y1, 0);
	collect_edge(ctx, rast, x0, y1, x0, y0, 0);
}

static const fz_rasterizer_fns deep_clip_fns =
{
	drop_deep_clip,
	forget_edges,
	NULL, /* postindex */
	collect_edge,
	collect_rect,
	NULL, /* gap */
	NULL, /* convert */
	NULL, /* is_rect */
	0 /* Not reusable */
};

/* Clears samples from up to to of one line. Their pixels must not be full. */
static void
clear_line(uint64_t *bits, const clip_row *row, int line, int from, int to)
{
	int p, last;

	from = fz_maxi(from, row->x0 * 8);
	to = fz_mini(to, row->x1 * 8);
	if (from >= to)
		return;
	last = (to - 1) >> 3;
	for (p = from >> 3; p <= last; p++)
	{
		int a = fz_maxi(from - p * 8, 0), b = fz_mini(to - p * 8, 8);
		bits[p] &= ~((uint64_t)((1 << b) - (1 << a)) << (line * 8));
	}
}

/* The end of a run of edges that starts outside the path: where it is left again. */
static int
span_end(const clip_edge *edge, int i, int end, int even_odd)
{
	int winding = 0;
	for (; i < end; i++)
	{
		winding += edge[i].winding;
		if (even_odd ? !(winding & 1) : winding == 0)
			break;
	}
	return i;
}

/* Clears what is outside the path in one row. The edges of its line n are
 * edge[start[n]] up to edge[start[n + 1]], from left to right. */
static void
clip_one_row(uint64_t *bits, clip_row *row, const clip_edge *edge, const int *start, int even_odd)
{
	/* What all eight lines have in common. */
	int left0 = INT_MAX, left1 = 0, right0 = INT_MAX, right1 = 0;
	int gap0 = INT_MAX, gap1 = 0;
	int pass, line, full0, full1, old0, old1, p;

	if (row->x0 >= row->x1)
		return;

	for (pass = 0; pass < 2; pass++)
	{
		for (line = 0; line < 8; line++)
		{
			int i = start[line], end = start[line + 1];
			int at = -1; /* where the span before ended */

			while (i < end)
			{
				int j = span_end(edge, i, end, even_odd);
				int from = edge[i].x;
				int to = edge[fz_mini(j, end - 1)].x;
				i = j + 1;
				if (from >= to)
					continue;
				if (pass == 1)
					clear_line(bits, row, line, fz_maxi(at, 0), from);
				else if (at < 0)
				{
					left0 = fz_mini(left0, from);
					left1 = fz_maxi(left1, from);
				}
				else if (at < from)
				{
					gap0 = fz_mini(gap0, at);
					gap1 = fz_maxi(gap1, from);
				}
				at = to;
			}
			if (pass == 1)
				clear_line(bits, row, line, fz_maxi(at, 0), INT_MAX);
			else if (at < 0)
				left1 = INT_MAX - 7, right0 = 0; /* nothing on this line */
			else
			{
				right0 = fz_mini(right0, at);
				right1 = fz_maxi(right1, at);
			}
		}
		if (pass == 1)
			break;

		full0 = fz_maxi(row->full0, (left1 + 7) >> 3);
		full1 = fz_mini(row->full1, right0 >> 3);
		if (gap0 < gap1)
		{
			/* Keep the wider side of what lies between the spans. */
			gap0 >>= 3;
			gap1 = (gap1 + 7) >> 3;
			if (gap0 - full0 >= full1 - gap1)
				full1 = fz_mini(full1, gap0);
			else
				full0 = fz_maxi(full0, gap1);
		}
		row->x0 = fz_maxi(row->x0, left0 >> 3);
		row->x1 = fz_mini(row->x1, (right1 + 7) >> 3);
		if (row->x0 >= row->x1)
		{
			row->x1 = row->x0;
			return;
		}
		if (full0 >= full1)
			full0 = full1 = row->x0;
		old0 = fz_maxi(row->full0, row->x0);
		old1 = fz_mini(row->full1, row->x1);
		for (p = old0; p < fz_mini(old1, full0); p++)
			bits[p] = ~(uint64_t)0;
		for (p = fz_maxi(old0, full1); p < old1; p++)
			bits[p] = ~(uint64_t)0;
		row->full0 = full0;
		row->full1 = full1;
	}
}

static int
cmp_edges(const void *a, const void *b)
{
	return ((const clip_edge *)a)->x - ((const clip_edge *)b)->x;
}

/* Puts the edges in order by line, and those of a line from left to right. */
static void
sort_edges(fz_context *ctx, fz_deep_clip *clip)
{
	int lines = (clip->y1 - clip->y0) * 8;
	int *start = clip->start;
	int i, line;

	if (clip->sorted_cap < clip->edges)
	{
		clip->sorted = fz_realloc_array(ctx, clip->sorted, clip->edge_cap, clip_edge);
		clip->sorted_cap = clip->edge_cap;
	}

	memset(start, 0, (lines + 2) * sizeof *start);
	for (i = 0; i < clip->edges; i++)
		start[clip->edge[i].line + 2]++;
	for (i = 2; i < lines + 2; i++)
		start[i] += start[i - 1];
	for (i = 0; i < clip->edges; i++)
		clip->sorted[start[clip->edge[i].line + 1]++] = clip->edge[i];

	for (line = 0; line < lines; line++)
	{
		clip_edge *e = clip->sorted + start[line];
		int n = start[line + 1] - start[line];
		if (n == 2 && e[0].x > e[1].x)
		{
			clip_edge t = e[0];
			e[0] = e[1];
			e[1] = t;
		}
		else if (n > 2)
			qsort(e, n, sizeof *e, cmp_edges);
	}
}

/* Applies a path to the rows from y0 up to y1. If it has too many edges to hold
 * them all, then to one half after the other. */
static void
apply_to_rows(fz_context *ctx, fz_deep_clip *clip, const clip_level *level, int y0, int y1)
{
	int y;

	clip->y0 = y0;
	clip->y1 = y1;
	clip->too_many = 0;
	fz_flatten_fill_path(ctx, &clip->super, level->path, level->ctm, level->flatness, clip->bbox, NULL);
	if (clip->too_many)
	{
		int middle = (y0 + y1) / 2;
		apply_to_rows(ctx, clip, level, y0, middle);
		apply_to_rows(ctx, clip, level, middle, y1);
		return;
	}
	sort_edges(ctx, clip);
	for (y = y0; y < y1; y++)
		clip_one_row(clip->bits + y * (size_t)clip->w, &clip->rows[y], clip->sorted, clip->start + (y - y0) * 8, level->even_odd);
}

static void
apply_level(fz_context *ctx, fz_deep_clip *clip, const clip_level *level)
{
	apply_to_rows(ctx, clip, level, 0, clip->h);
}

/* Copies the pixels at the edges of the clip. The others are full or empty. */
static void
copy_clip(const fz_deep_clip *clip, uint64_t *bits, clip_row *rows, const uint64_t *from_bits, const clip_row *from_rows)
{
	int y;
	for (y = 0; y < clip->h; y++)
	{
		size_t at = y * (size_t)clip->w;
		clip_row row = from_rows[y];
		rows[y] = row;
		if (row.x0 < row.x1)
		{
			int left = fz_clampi(row.full0, row.x0, row.x1), right = fz_clampi(row.full1, row.x0, row.x1);
			memcpy(bits + at + row.x0, from_bits + at + row.x0, (left - row.x0) * sizeof *bits);
			memcpy(bits + at + right, from_bits + at + right, (row.x1 - right) * sizeof *bits);
		}
	}
}

static void
clear_deep_clip(fz_deep_clip *clip)
{
	int y;
	for (y = 0; y < clip->h; y++)
	{
		clip->rows[y].x0 = clip->rows[y].full0 = 0;
		clip->rows[y].x1 = clip->rows[y].full1 = clip->w;
	}
}

fz_deep_clip *
fz_new_deep_clip(fz_context *ctx, const fz_aa_context *aa, fz_irect bbox)
{
	fz_deep_clip *clip = fz_new_derived_rasterizer(ctx, fz_deep_clip, &deep_clip_fns);

	fz_try(ctx)
	{
		clip->super.aa = *aa;
		clip->bbox = bbox;
		clip->w = fz_irect_width(bbox);
		clip->h = fz_irect_height(bbox);
		clip->bits = Memento_label(fz_malloc_array(ctx, clip->w * (size_t)clip->h, uint64_t), "clip_bits");
		clip->rows = fz_malloc_array(ctx, clip->h, clip_row);
		clip->start = fz_malloc_array(ctx, clip->h * 8 + 2, int);
		clip->refreshed = INT_MAX;
		clear_deep_clip(clip);
	}
	fz_catch(ctx)
	{
		fz_drop_deep_clip(ctx, clip);
		fz_rethrow(ctx);
	}
	return clip;
}

void
fz_drop_deep_clip(fz_context *ctx, fz_deep_clip *clip)
{
	if (clip)
		drop_deep_clip(ctx, &clip->super);
}

/* Which levels to save on the way from some to all. Never more than have room. */
static int
levels_to_save(fz_deep_clip *clip, int from, int save[MOST_SAVED])
{
	int n = 0;

	if (clip->refreshed <= clip->levels)
	{
		/* Many paths may follow each other on top of the same deep clip. */
		if (clip->refreshed - from < LEVELS_TO_SAVE)
			return 0;
		if (clip->saves == MOST_SAVED)
		{
			saved_clip first = clip->saved[0];
			memmove(clip->saved, clip->saved + 1, (MOST_SAVED - 1) * sizeof *clip->saved);
			clip->saved[MOST_SAVED - 1] = first;
			clip->saves--;
		}
		save[n++] = clip->refreshed;
		return n;
	}
	/* The clips are ending, so save closer and closer to the last one. */
	while (clip->saves + n < MOST_SAVED && clip->levels - from >= LEVELS_TO_SAVE)
	{
		from += (clip->levels - from) / 2;
		save[n++] = from;
	}
	return n;
}

static void
save_clip(fz_context *ctx, fz_deep_clip *clip, int levels)
{
	saved_clip *saved = &clip->saved[clip->saves];

	if (!saved->bits)
		saved->bits = Memento_label(fz_malloc_array(ctx, clip->w * (size_t)clip->h, uint64_t), "clip_saved_bits");
	if (!saved->rows)
		saved->rows = fz_malloc_array(ctx, clip->h, clip_row);
	copy_clip(clip, saved->bits, saved->rows, clip->bits, clip->rows);
	saved->levels = levels;
	clip->saves++;
}

void
fz_refresh_deep_clip(fz_context *ctx, fz_deep_clip *clip)
{
	int save[MOST_SAVED];
	int i, from = 0, next = 0, n;

	if (!clip->stale)
		return;
	if (clip->saves > 0)
	{
		const saved_clip *saved = &clip->saved[clip->saves - 1];
		copy_clip(clip, clip->bits, clip->rows, saved->bits, saved->rows);
		from = saved->levels;
	}
	else
		clear_deep_clip(clip);
	n = levels_to_save(clip, from, save);
	for (i = from; i < clip->levels; i++)
	{
		apply_level(ctx, clip, &clip->level[i]);
		if (next < n && save[next] == i + 1)
		{
			save_clip(ctx, clip, i + 1);
			next++;
		}
	}
	clip->stale = 0;
	clip->refreshed = clip->levels;
}

void
fz_begin_deep_clip_level(fz_context *ctx, fz_deep_clip *clip, const fz_path *path, fz_matrix ctm, float flatness, int even_odd)
{
	clip_level *level;

	fz_refresh_deep_clip(ctx, clip);
	if (clip->levels == clip->level_cap)
	{
		int cap = fz_maxi(clip->level_cap * 2, 64);
		clip->level = fz_realloc_array(ctx, clip->level, cap, clip_level);
		clip->level_cap = cap;
	}
	level = &clip->level[clip->levels];
	level->path = fz_keep_path(ctx, path);
	level->ctm = ctm;
	level->flatness = flatness;
	level->even_odd = even_odd;
	clip->levels++;
	apply_level(ctx, clip, level);
}

int
fz_end_deep_clip_level(fz_context *ctx, fz_deep_clip *clip)
{
	fz_drop_path(ctx, clip->level[--clip->levels].path);
	while (clip->saves > 0 && clip->saved[clip->saves - 1].levels > clip->levels)
		clip->saves--;
	clip->stale = 1;
	return clip->levels;
}

const uint64_t *
fz_deep_clip_row(const fz_deep_clip *clip, int y, int zone[4])
{
	const clip_row *row = &clip->rows[y - clip->bbox.y0];

	zone[0] = clip->bbox.x0 + row->x0;
	zone[1] = clip->bbox.x0 + row->full0;
	zone[2] = clip->bbox.x0 + row->full1;
	zone[3] = clip->bbox.x0 + row->x1;
	return clip->bits + (y - clip->bbox.y0) * (size_t)clip->w;
}

int
fz_deep_clip_left(const fz_deep_clip *clip)
{
	return clip->bbox.x0;
}

fz_pixmap *
fz_new_mask_from_deep_clip(fz_context *ctx, const fz_deep_clip *clip)
{
	fz_pixmap *mask = fz_new_pixmap_with_bbox(ctx, NULL, clip->bbox, NULL, 1);
	int x, y;

	fz_clear_pixmap(ctx, mask);
	for (y = 0; y < clip->h; y++)
	{
		const clip_row *row = &clip->rows[y];
		const uint64_t *bits = clip->bits + y * (size_t)clip->w;
		unsigned char *d = mask->samples + y * mask->stride;
		for (x = row->x0; x < row->x1; x++)
			d[x] = x >= row->full0 && x < row->full1 ? 255 : fz_deep_clip_coverage(bits[x]);
	}
	return mask;
}
