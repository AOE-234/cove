// Copyright (C) 2004-2025 Artifex Software, Inc.
//
// This file is part of MuPDF.
//
// MuPDF is free software: you can redistribute it and/or modify it under the
// terms of the GNU Affero General Public License as published by the Free
// Software Foundation, either version 3 of the License, or (at your option)
// any later version.
//
// MuPDF is distributed in the hope that it will be useful, but WITHOUT ANY
// WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS
// FOR A PARTICULAR PURPOSE. See the GNU Affero General Public License for more
// details.
//
// You should have received a copy of the GNU Affero General Public License
// along with MuPDF. If not, see <https://www.gnu.org/licenses/agpl-3.0.en.html>
//
// Alternative licensing terms are available from the licensor.
// For commercial licensing, see <https://www.artifex.com/> or contact
// Artifex Software, Inc., 39 Mesa Street, Suite 108A, San Francisco,
// CA 94129, USA, for further information.

#include "mupdf/fitz.h"
#include "draw-imp.h"

#include <assert.h>
#include <limits.h>
#include <math.h>
#include <stdlib.h>
#include <string.h>

#ifdef __ARM_NEON
#include <arm_neon.h>
#endif

/*
 * Global Edge List -- list of straight path segments for scan conversion
 *
 * Stepping along the edges is with Bresenham's line algorithm.
 *
 * See Mike Abrash -- Graphics Programming Black Book (notably chapter 40)
 */

typedef struct fz_edge_s
{
	int x, e, h, y;
	int adj_up, adj_down;
	int xmove;
	int xdir, ydir; /* -1 or +1 */
} fz_edge;

typedef struct fz_gel_s
{
	fz_rasterizer super;
	int cap, len;
	int sides; /* the edges of the whole shape, also those outside the clip */
	fz_edge *edges;
	int acap, alen;
	fz_edge **active;
	int bcap;
	unsigned char *alphas;
	int *deltas;
	struct fz_run *runs;
} fz_gel;

static int
fz_reset_gel(fz_context *ctx, fz_rasterizer *rast)
{
	fz_gel *gel = (fz_gel *)rast;

	gel->len = 0;
	gel->alen = 0;
	gel->sides = 0;

	return 0;
}

static void
fz_drop_gel(fz_context *ctx, fz_rasterizer *rast)
{
	fz_gel *gel = (fz_gel *)rast;
	if (gel == NULL)
		return;
	fz_free(ctx, gel->active);
	fz_free(ctx, gel->edges);
	fz_free(ctx, gel->alphas);
	fz_free(ctx, gel->deltas);
	fz_free(ctx, gel->runs);
	fz_free(ctx, gel);
}

/* Take an edge some rows further, as that many steps of advance_active would. */
static inline void
skip_rows(fz_edge *edge, int rows)
{
	int64_t e = edge->e + (int64_t)rows * edge->adj_up;
	int64_t turns = (e + edge->adj_down - 1) / edge->adj_down;

	edge->x += rows * edge->xmove + (int)turns * edge->xdir;
	edge->e = (int)(e - turns * edge->adj_down);
	edge->y += rows;
	edge->h -= rows;
}

/* Cove: an edge that begins above the clip is stepped to it, and one that
 * crosses its sides is limited to it row by row. Cutting an edge moved it by a
 * fraction of a pixel, so that a shape depended on which tile or strip of the
 * page was being drawn. */
static void
fz_insert_gel_raw(fz_context *ctx, fz_rasterizer *ras, int x0, int y0, int x1, int y1)
{
	fz_gel *gel = (fz_gel *)ras;
	fz_edge *edge;
	int dx, dy;
	int winding;
	int width;
	int tmp;

	if (y0 == y1)
		return;

	if (y0 > y1) {
		winding = -1;
		tmp = x0; x0 = x1; x1 = tmp;
		tmp = y0; y0 = y1; y1 = tmp;
	}
	else
		winding = 1;

	if (y1 <= ras->clip.y0 || y0 >= ras->clip.y1)
		return;

	if (gel->len + 1 == gel->cap) {
		int new_cap = gel->cap * 2;
		gel->edges = fz_realloc_array(ctx, gel->edges, new_cap, fz_edge);
		gel->cap = new_cap;
	}

	edge = &gel->edges[gel->len++];

	dy = y1 - y0;
	dx = x1 - x0;
	width = fz_absi(dx);

	edge->xdir = dx > 0 ? 1 : -1;
	edge->ydir = winding;
	edge->x = x0;
	edge->y = y0;
	edge->h = dy;
	edge->adj_down = dy;

	/* initial error term going l->r and r->l */
	if (dx >= 0)
		edge->e = 0;
	else
		edge->e = -dy + 1;

	/* y-major edge */
	if (dy >= width) {
		edge->xmove = 0;
		edge->adj_up = width;
	}

	/* x-major edge */
	else {
		edge->xmove = (width / dy) * edge->xdir;
		edge->adj_up = width % dy;
	}

	if (y0 < ras->clip.y0)
		skip_rows(edge, ras->clip.y0 - y0);
	if (y1 > ras->clip.y1)
	{
		fz_edge last = *edge;
		edge->h = ras->clip.y1 - edge->y;
		skip_rows(&last, edge->h);
		x1 = last.x;
		y1 = ras->clip.y1;
	}
	x0 = fz_clampi(edge->x, ras->clip.x0, ras->clip.x1);
	x1 = fz_clampi(x1, ras->clip.x0, ras->clip.x1);
	gel->super.bbox.x0 = fz_mini(gel->super.bbox.x0, fz_mini(x0, x1));
	gel->super.bbox.x1 = fz_maxi(gel->super.bbox.x1, fz_maxi(x0, x1));
	gel->super.bbox.y0 = fz_mini(gel->super.bbox.y0, edge->y);
	gel->super.bbox.y1 = fz_maxi(gel->super.bbox.y1, y1);
}

/* Cove: the part of an edge that is within the limits. What lies beside them
 * becomes upright, so that it still counts for what is to the right of it. */
static void
insert_far_edge(fz_context *ctx, fz_rasterizer *ras, double x0, double y0, double x1, double y1, double xlimit, double ylimit)
{
	double top = fz_clampd(y0, -ylimit, ylimit);
	double end = fz_clampd(y1, -ylimit, ylimit);
	double dx = x1 - x0, dy = y1 - y0;
	double near = dx > 0 ? -xlimit : xlimit;
	double t[4];
	int i, x[4], y[4];

	if (top == end)
		return;
	t[0] = (top - y0) / dy;
	t[3] = (end - y0) / dy;
	t[1] = dx == 0 ? t[0] : fz_clampd((near - x0) / dx, t[0], t[3]);
	t[2] = dx == 0 ? t[0] : fz_clampd((-near - x0) / dx, t[0], t[3]);
	for (i = 0; i < 4; i++)
	{
		x[i] = (int)fz_clampd(x0 + t[i] * dx, -xlimit, xlimit);
		y[i] = (int)fz_clampd(y0 + t[i] * dy, -ylimit, ylimit);
	}
	for (i = 0; i < 3; i++)
		fz_insert_gel_raw(ctx, ras, x[i], y[i], x[i + 1], y[i + 1]);
}

static void
fz_insert_gel(fz_context *ctx, fz_rasterizer *ras, float fx0, float fy0, float fx1, float fy1, int rev)
{
	int x0, y0, x1, y1;
	const int hscale = fz_rasterizer_aa_hscale(ras);
	const int vscale = fz_rasterizer_aa_vscale(ras);

	fx0 = floorf(fx0 * hscale);
	fx1 = floorf(fx1 * hscale);
	fy0 = floorf(fy0 * vscale);
	fy1 = floorf(fy1 * vscale);

	if (fy0 != fy1)
		((fz_gel *)ras)->sides++;

	/* Cove: moving only the end that is too far away would turn the edge. */
	if (!(fz_max(fabsf(fx0), fabsf(fx1)) <= BBOX_MAX * hscale && fz_max(fabsf(fy0), fabsf(fy1)) <= BBOX_MAX * vscale))
	{
		insert_far_edge(ctx, ras, fx0, fy0, fx1, fy1, BBOX_MAX * hscale, BBOX_MAX * vscale);
		return;
	}

	x0 = (int)fx0;
	y0 = (int)fy0;
	x1 = (int)fx1;
	y1 = (int)fy1;

	if (fz_maxi(y0, y1) <= ras->clip.y0 || fz_mini(y0, y1) >= ras->clip.y1)
		return;

	/* Upright edges are faster, and out there one is as good. */
	if (x0 < ras->clip.x0 && x1 < ras->clip.x0)
		x0 = x1 = ras->clip.x0;
	if (x0 > ras->clip.x1 && x1 > ras->clip.x1)
		x0 = x1 = ras->clip.x1;

	fz_insert_gel_raw(ctx, ras, x0, y0, x1, y1);
}

static void
fz_insert_gel_rect(fz_context *ctx, fz_rasterizer *ras, float fx0, float fy0, float fx1, float fy1)
{
	int x0, y0, x1, y1;
	const int hscale = fz_rasterizer_aa_hscale(ras);
	const int vscale = fz_rasterizer_aa_vscale(ras);

	fx0 = floorf(fx0 * hscale);
	fx1 = floorf(fx1 * hscale);
	if (fx1 == fx0)
		fx1++;
	fy0 = floorf(fy0 * vscale);
	fy1 = floorf(fy1 * vscale);
	if (fy1 == fy0)
		fy1++;

	fx0 = fz_clamp(fx0, ras->clip.x0, ras->clip.x1);
	fx1 = fz_clamp(fx1, ras->clip.x0, ras->clip.x1);
	fy0 = fz_clamp(fy0, ras->clip.y0, ras->clip.y1);
	fy1 = fz_clamp(fy1, ras->clip.y0, ras->clip.y1);

	/* Call fz_clamp so that clamping is done in the float domain, THEN
	 * cast down to an int. Calling fz_clampi causes problems due to the
	 * implicit cast down from float to int of the first argument
	 * over/underflowing and flipping sign at extreme values. */
	x0 = (int)fz_clamp(fx0, BBOX_MIN * hscale, BBOX_MAX * hscale);
	y0 = (int)fz_clamp(fy0, BBOX_MIN * vscale, BBOX_MAX * vscale);
	x1 = (int)fz_clamp(fx1, BBOX_MIN * hscale, BBOX_MAX * hscale);
	y1 = (int)fz_clamp(fy1, BBOX_MIN * vscale, BBOX_MAX * vscale);

	((fz_gel *)ras)->sides += 2;
	fz_insert_gel_raw(ctx, ras, x1, y0, x1, y1);
	fz_insert_gel_raw(ctx, ras, x0, y1, x0, y0);
}

static int
cmpedge(const void *va, const void *vb)
{
	const fz_edge *a = va;
	const fz_edge *b = vb;
	return a->y - b->y;
}

static void
sort_gel(fz_context *ctx, fz_gel *gel)
{
	fz_edge *a = gel->edges;
	int n = gel->len;
	int h, i, k;
	fz_edge t;

	/* quick sort for long lists */
	if (n > 10000)
	{
		qsort(a, n, sizeof *a, cmpedge);
		return;
	}

	/* shell sort for short lists */
	h = 1;
	if (n < 14) {
		h = 1;
	}
	else {
		while (h < n)
			h = 3 * h + 1;
		h /= 3;
		h /= 3;
	}

	while (h > 0)
	{
		for (i = 0; i < n; i++) {
			t = a[i];
			k = i - h;
			/* TODO: sort on y major, x minor */
			while (k >= 0 && a[k].y > t.y) {
				a[k + h] = a[k];
				k -= h;
			}
			a[k + h] = t;
		}
		h /= 3;
	}
}

static int
fz_is_rect_gel(fz_context *ctx, fz_rasterizer *ras)
{
	fz_gel *gel = (fz_gel *)ras;
	/* a rectangular path is converted into two vertical edges of identical height */
	if (gel->len == 2 && gel->sides == 2)
	{
		fz_edge *a = gel->edges + 0;
		fz_edge *b = gel->edges + 1;
		return a->y == b->y && a->h == b->h &&
			a->xmove == 0 && a->adj_up == 0 &&
			b->xmove == 0 && b->adj_up == 0;
	}
	return 0;
}

/*
 * Active Edge List -- keep track of active edges while sweeping
 */

static void
sort_edges(fz_edge **a, int n)
{
	int h, i, k;
	fz_edge *t;

	h = 1;
	if (n < 14) {
		h = 1;
	}
	else {
		while (h < n)
			h = 3 * h + 1;
		h /= 3;
		h /= 3;
	}

	while (h > 0)
	{
		for (i = 0; i < n; i++) {
			t = a[i];
			k = i - h;
			while (k >= 0 && a[k]->x > t->x) {
				a[k + h] = a[k];
				k -= h;
			}
			a[k + h] = t;
		}

		h /= 3;
	}
}

/* Cove: sorts the active edges by x. The first kept of them were in order on the
 * line above, and seldom change places. The others start on this line. */
static void
sort_active(fz_gel *gel, int kept)
{
	fz_edge **a = gel->active;
	int n = gel->alen;
	int i, k, moves = 0;

	for (i = 1; i < kept; i++)
	{
		fz_edge *t = a[i];
		for (k = i - 1; k >= 0 && a[k]->x > t->x; k--)
			a[k + 1] = a[k];
		a[k + 1] = t;
		moves += i - 1 - k;
		if (moves > 4 * n)
		{
			sort_edges(a, n);
			return;
		}
	}

	if (kept < n)
	{
		/* There is room for them behind the active edges. */
		fz_edge **fresh = a + gel->acap;
		int j = n - kept - 1;

		sort_edges(a + kept, n - kept);
		if (kept == 0 || a[kept - 1]->x <= a[kept]->x)
			return;
		memcpy(fresh, a + kept, (n - kept) * sizeof *a);
		for (i = kept - 1, k = n - 1; j >= 0; k--)
			a[k] = i >= 0 && a[i]->x > fresh[j]->x ? a[i--] : fresh[j--];
	}
}

static int
insert_active(fz_context *ctx, fz_gel *gel, int y, int *e_)
{
	int h_min = INT_MAX;
	int e = *e_;
	int kept = gel->alen;

	/* insert edges that start here */
	if (e < gel->len && gel->edges[e].y == y)
	{
		do {
			if (gel->alen + 1 == gel->acap) {
				int newcap = gel->acap * 2;
				fz_edge **newactive = fz_realloc_array(ctx, gel->active, newcap * (size_t)2, fz_edge*);
				gel->active = newactive;
				gel->acap = newcap;
			}
			gel->active[gel->alen++] = &gel->edges[e++];
		} while (e < gel->len && gel->edges[e].y == y);
		*e_ = e;
	}

	if (e < gel->len)
		h_min = gel->edges[e].y - y;

	for (e=0; e < gel->alen; e++)
	{
		if (gel->active[e]->xmove != 0 || gel->active[e]->adj_up != 0)
		{
			h_min = 1;
			break;
		}
		if (gel->active[e]->h < h_min)
		{
			h_min = gel->active[e]->h;
			if (h_min == 1)
				break;
		}
	}

	sort_active(gel, kept);

	return h_min;
}

static void
advance_active(fz_context *ctx, fz_gel *gel, int inc)
{
	fz_edge *edge;
	int i, left = 0;

	for (i = 0; i < gel->alen; i++)
	{
		edge = gel->active[i];

		edge->h -= inc;

		/* Those that go on stay in order. */
		if (edge->h != 0)
		{
			edge->x += edge->xmove;
			edge->e += edge->adj_up;
			if (edge->e > 0) {
				edge->x += edge->xdir;
				edge->e -= edge->adj_down;
			}
			gel->active[left++] = edge;
		}
	}
	gel->alen = left;
}

/*
 * Anti-aliased scan conversion.
 */

static inline void
add_span_aa(fz_context *ctx, fz_gel *gel, int *list, int x0, int x1, int xofs, int h)
{
	int x0pix, x0sub;
	int x1pix, x1sub;
	const int hscale = fz_rasterizer_aa_hscale(&gel->super);

	x0 = fz_clampi(x0, gel->super.clip.x0, gel->super.clip.x1);
	x1 = fz_clampi(x1, gel->super.clip.x0, gel->super.clip.x1);
	if (x0 == x1)
		return;

	/* x between 0 and width of bbox */
	x0 -= xofs;
	x1 -= xofs;

	/* The cast to unsigned below helps the compiler produce faster
	 * code on ARMs as the multiply by reciprocal trick it uses does not
	 * need to correct for signedness. */
	x0pix = ((unsigned int)x0) / hscale;
	x0sub = ((unsigned int)x0) % hscale;
	x1pix = ((unsigned int)x1) / hscale;
	x1sub = ((unsigned int)x1) % hscale;

	if (x0pix == x1pix)
	{
		list[x0pix] += h*(x1sub - x0sub);
		list[x0pix+1] += h*(x0sub - x1sub);
	}

	else
	{
		list[x0pix] += h*(hscale - x0sub);
		list[x0pix+1] += h*x0sub;
		list[x1pix] += h*(x1sub - hscale);
		list[x1pix+1] += h*-x1sub;
	}
}

static inline void
non_zero_winding_aa(fz_context *ctx, fz_gel *gel, int *list, int xofs, int h)
{
	int winding = 0;
	int x = 0;
	int i;

	for (i = 0; i < gel->alen; i++)
	{
		if (!winding && (winding + gel->active[i]->ydir))
			x = gel->active[i]->x;
		if (winding && !(winding + gel->active[i]->ydir))
			add_span_aa(ctx, gel, list, x, gel->active[i]->x, xofs, h);
		winding += gel->active[i]->ydir;
	}
}

static inline void
even_odd_aa(fz_context *ctx, fz_gel *gel, int *list, int xofs, int h)
{
	int even = 0;
	int x = 0;
	int i;

	for (i = 0; i < gel->alen; i++)
	{
		if (!even)
			x = gel->active[i]->x;
		else
			add_span_aa(ctx, gel, list, x, gel->active[i]->x, xofs, h);
		even = !even;
	}
}

/* Cove: a row is painted in parts. Where the shape covers a stretch of pixels
 * fully, or not at all, no mask is needed. */
#define RUN_MIN 16

enum { RUN_MASK, RUN_SOLID, RUN_EMPTY };

typedef struct fz_run
{
	int end;
	int kind;
} fz_run;

static inline int
next_change(const int *deltas, int i, int end)
{
#ifdef __ARM_NEON
	for (; i + 8 <= end; i += 8)
	{
		int32x4_t any = vorrq_s32(vld1q_s32(deltas + i), vld1q_s32(deltas + i + 4));
		if (vmaxvq_u32(vreinterpretq_u32_s32(any)))
			break;
	}
#endif
	while (i < end && deltas[i] == 0)
		i++;
	return i;
}

/* Splits columns from to end of a row into runs, and writes the masks. */
static int
split_row_aa(fz_run *runs, unsigned char *alphas, const int *deltas, int from, int end, int scale, int solid)
{
	int i, next, d = 0, len = 0;
	(void)scale; /* Avoid warnings in some builds */

	for (i = 0; i < from; i++)
		d += deltas[i];
	for (; i < end; i = next)
	{
		int kind = RUN_MASK;
		unsigned char a;

		d += deltas[i];
		a = AA_SCALE(scale, d);
		next = next_change(deltas, i + 1, end);
		if (next - i >= RUN_MIN && (a == 0 || (a == 255 && solid)))
			kind = a ? RUN_SOLID : RUN_EMPTY;
		else
			memset(alphas + i, a, next - i);
		if (kind != RUN_MASK || len == 0 || runs[len-1].kind != RUN_MASK)
			runs[len++].kind = kind;
		runs[len-1].end = next;
	}
	return len;
}

typedef struct
{
	fz_pixmap *dst;
	int x; /* of column 0 */
	unsigned char *color;
	void *fn;
	fz_solid_color_painter_t *solid;
	fz_overprint *eop;
	const fz_deep_clip *within;
} fz_blit;

static void
blit_run(const fz_blit *b, int y, int kind, int from, int end, const unsigned char *alphas)
{
	fz_pixmap *dst = b->dst;
	unsigned char *dp = dst->samples + (y - dst->y) * (size_t)dst->stride + (b->x + from - dst->x) * (size_t)dst->n;
	int w = end - from;

	if (kind == RUN_MASK && b->color)
		(*(fz_span_color_painter_t *)b->fn)(dp, alphas, dst->n, w, b->color, dst->alpha, b->eop);
	else if (kind == RUN_MASK)
		(*(fz_span_painter_t *)b->fn)(dp, dst->alpha, alphas, 1, 0, w, 255, b->eop);
	else if (kind == RUN_SOLID && b->color)
		(*b->solid)(dp, dst->n, w, b->color, dst->alpha, b->eop);
	else if (kind == RUN_SOLID)
		memset(dp, 255, w);
}

/* Cove: the part of a run that is inside a deep clip. */
static void
blit_run_within(const fz_blit *b, int y, int kind, int from, int end, const unsigned char *alphas)
{
	unsigned char mask[64];
	int zone[4];
	const uint64_t *samples = fz_deep_clip_row(b->within, y, zone) + (b->x - fz_deep_clip_left(b->within));
	int full0 = fz_clampi(zone[1] - b->x, from, end);
	int full1 = fz_clampi(zone[2] - b->x, full0, end);
	int i, k;

	from = fz_maxi(from, zone[0] - b->x);
	end = fz_mini(end, zone[3] - b->x);
	while (from < end)
	{
		int next = fz_mini(from < full0 ? full0 : end, from + (int)sizeof mask);
		if (from >= full0 && from < full1)
		{
			next = full1;
			blit_run(b, y, kind, from, next, alphas + from);
		}
		else
		{
			for (i = from, k = 0; i < next; i++, k++)
			{
				mask[k] = fz_deep_clip_coverage(samples[i]);
				if (kind == RUN_MASK)
					mask[k] = fz_mul255(mask[k], alphas[i]);
			}
			blit_run(b, y, RUN_MASK, from, next, mask);
		}
		from = next;
	}
}

static void
blit_aa(const fz_blit *b, int y, const fz_run *runs, int len, const unsigned char *alphas, int from)
{
	int i;

	for (i = 0; i < len; i++)
	{
		if (runs[i].kind != RUN_EMPTY)
		{
			if (b->within)
				blit_run_within(b, y, runs[i].kind, from, runs[i].end, alphas);
			else
				blit_run(b, y, runs[i].kind, from, runs[i].end, alphas + from);
		}
		from = runs[i].end;
	}
}

static void
fz_scan_convert_aa(fz_context *ctx, fz_gel *gel, int eofill, const fz_irect *clip, fz_pixmap *dst, unsigned char *color, void *painter, fz_overprint *eop)
{
	unsigned char *alphas;
	int *deltas;
	fz_run *runs;
	int len;
	int y, e;
	int yd, yc;
	int height, h0, rh;
	int bcap;
	const int hscale = fz_rasterizer_aa_hscale(&gel->super);
	const int vscale = fz_rasterizer_aa_vscale(&gel->super);
	const int scale = fz_rasterizer_aa_scale(&gel->super);

	int xmin = fz_idiv(gel->super.bbox.x0, hscale);
	int xmax = fz_idiv_up(gel->super.bbox.x1, hscale);

	int xofs = xmin * hscale;

	int skipx = clip->x0 - xmin;
	int end = skipx + clip->x1 - clip->x0;
	fz_solid_color_painter_t *solid = color ? fz_get_solid_color_painter(dst->n, color, dst->alpha, eop) : NULL;
	int has_solid = color ? solid != NULL : dst->n == 1;
	fz_blit blit = { dst, xmin, color, painter, solid, eop, gel->super.within };

	if (gel->len == 0)
		return;

	assert(xmin < xmax);
	assert(clip->x0 >= xmin);
	assert(clip->x1 <= xmax);

	bcap = xmax - xmin + 2; /* big enough for both alphas and deltas */
	if (bcap > gel->bcap)
	{
		gel->bcap = bcap;
		fz_free(ctx, gel->alphas);
		fz_free(ctx, gel->deltas);
		fz_free(ctx, gel->runs);
		gel->alphas = NULL;
		gel->deltas = NULL;
		gel->runs = NULL;
		gel->alphas = Memento_label(fz_malloc_array(ctx, bcap, unsigned char), "gel_alphas");
		gel->deltas = Memento_label(fz_malloc_array(ctx, bcap, int), "gel_deltas");
		/* Every second run at least is RUN_MIN long. */
		gel->runs = Memento_label(fz_malloc_array(ctx, bcap / RUN_MIN * 2 + 3, fz_run), "gel_runs");
	}
	alphas = gel->alphas;
	deltas = gel->deltas;
	runs = gel->runs;

	memset(deltas, 0, (xmax - xmin + 1) * sizeof(int));
	gel->alen = 0;

	/* The theory here is that we have a list of the edges (gel) of length
	 * gel->len. We have an initially empty list of 'active' edges (of
	 * length gel->alen). As we increase y, we move any edge that is
	 * active at this point into the active list. We know that any edge
	 * before index 'e' is either active, or has been retired.
	 * Once the length of the active list is 0, and e has reached gel->len
	 * we know we are finished.
	 *
	 * As we move through the list, we group fz_aa_vscale 'sub scanlines'
	 * into single scanlines, and we blit them.
	 */

	e = 0;
	y = gel->edges[0].y;
	yd = fz_idiv(y, vscale);

	/* Quickly skip to the start of the clip region */
	while (yd < clip->y0 && (gel->alen > 0 || e < gel->len))
	{
		/* rh = remaining height = number of subscanlines left to be
		 * inserted into the current scanline, which will be plotted
		 * at yd. */
		rh = (yd+1)*vscale - y;

		/* height = The number of subscanlines with identical edge
		 * positions (i.e. 1 if we have any non vertical edges). */
		height = insert_active(ctx, gel, y, &e);
		h0 = height;
		if (h0 >= rh)
		{
			/* We have enough subscanlines to skip to the next
			 * scanline. */
			h0 -= rh;
			yd++;
		}
		/* Skip any whole scanlines we can */
		while (yd < clip->y0 && h0 >= vscale)
		{
			h0 -= vscale;
			yd++;
		}
		/* If we haven't hit the start of the clip region, then we
		 * have less than a scanline left. */
		if (yd < clip->y0)
		{
			h0 = 0;
		}
		height -= h0;
		advance_active(ctx, gel, height);

		y += height;
	}

	/* Now do the active lines */
	while (gel->alen > 0 || e < gel->len)
	{
		yc = fz_idiv(y, vscale);	/* yc = current scanline */
		/* rh = remaining height = number of subscanlines left to be
		 * inserted into the current scanline, which will be plotted
		 * at yd. */
		rh = (yc+1)*vscale - y;
		if (yc != yd)
		{
			len = split_row_aa(runs, alphas, deltas, skipx, end, scale, has_solid);
			blit_aa(&blit, yd, runs, len, alphas, skipx);
			memset(deltas, 0, end * sizeof(int));
		}
		yd = yc;
		if (yd >= clip->y1)
			break;

		/* height = The number of subscanlines with identical edge
		 * positions (i.e. 1 if we have any non vertical edges). */
		height = insert_active(ctx, gel, y, &e);
		h0 = height;
		if (h0 > rh)
		{
			if (rh < vscale)
			{
				/* We have to finish a scanline off, and we
				 * have more sub scanlines than will fit into
				 * it. */
				if (eofill)
					even_odd_aa(ctx, gel, deltas, xofs, rh);
				else
					non_zero_winding_aa(ctx, gel, deltas, xofs, rh);
				len = split_row_aa(runs, alphas, deltas, skipx, end, scale, has_solid);
				blit_aa(&blit, yd, runs, len, alphas, skipx);
				memset(deltas, 0, end * sizeof(int));
				yd++;
				if (yd >= clip->y1)
					break;
				h0 -= rh;
			}
			if (h0 > vscale)
			{
				/* Calculate the deltas for any completely full
				 * scanlines. */
				h0 -= vscale;
				if (eofill)
					even_odd_aa(ctx, gel, deltas, xofs, vscale);
				else
					non_zero_winding_aa(ctx, gel, deltas, xofs, vscale);
				len = split_row_aa(runs, alphas, deltas, skipx, end, scale, has_solid);
				do
				{
					/* Do any successive whole scanlines - no need
					 * to recalculate deltas here. */
					blit_aa(&blit, yd, runs, len, alphas, skipx);
					yd++;
					if (yd >= clip->y1)
						goto clip_ended;
					h0 -= vscale;
				}
				while (h0 > 0);
				/* If we have exactly one full scanline left
				 * to go, then the deltas/alphas are set up
				 * already. */
				if (h0 == 0)
					goto advance;
				memset(deltas, 0, end * sizeof(int));
				h0 += vscale;
			}
		}
		if (eofill)
			even_odd_aa(ctx, gel, deltas, xofs, h0);
		else
			non_zero_winding_aa(ctx, gel, deltas, xofs, h0);
advance:
		advance_active(ctx, gel, height);

		y += height;
	}

	if (yd < clip->y1)
	{
		len = split_row_aa(runs, alphas, deltas, skipx, end, scale, has_solid);
		blit_aa(&blit, yd, runs, len, alphas, skipx);
	}
clip_ended:
	;
}

/*
 * Sharp (not anti-aliased) scan conversion
 */

static inline void
blit_sharp(int x0, int x1, int y, const fz_irect *clip, fz_pixmap *dst, unsigned char *color, fz_solid_color_painter_t *fn, fz_overprint *eop)
{
	unsigned char *dp;
	int da = dst->alpha;
	x0 = fz_clampi(x0, clip->x0, clip->x1);
	x1 = fz_clampi(x1, clip->x0, clip->x1);
	if (x0 < x1)
	{
		dp = dst->samples + (y - dst->y) * (size_t)dst->stride + (x0 - dst->x) * (size_t)dst->n;
		if (color)
			(*fn)(dp, dst->n, x1 - x0, color, da, eop);
		else
			memset(dp, 255, x1-x0);
	}
}

static inline void
non_zero_winding_sharp(fz_context *ctx, fz_gel *gel, int y, const fz_irect *clip, fz_pixmap *dst, unsigned char *color, fz_solid_color_painter_t *fn, fz_overprint *eop)
{
	int winding = 0;
	int x = 0;
	int i;
	for (i = 0; i < gel->alen; i++)
	{
		if (!winding && (winding + gel->active[i]->ydir))
			x = gel->active[i]->x;
		if (winding && !(winding + gel->active[i]->ydir))
			blit_sharp(x, gel->active[i]->x, y, clip, dst, color, fn, eop);
		winding += gel->active[i]->ydir;
	}
}

static inline void
even_odd_sharp(fz_context *ctx, fz_gel *gel, int y, const fz_irect *clip, fz_pixmap *dst, unsigned char *color, fz_solid_color_painter_t *fn, fz_overprint *eop)
{
	int even = 0;
	int x = 0;
	int i;
	for (i = 0; i < gel->alen; i++)
	{
		if (!even)
			x = gel->active[i]->x;
		else
			blit_sharp(x, gel->active[i]->x, y, clip, dst, color, fn, eop);
		even = !even;
	}
}

static void
fz_scan_convert_sharp(fz_context *ctx,
	fz_gel *gel, int eofill, const fz_irect *clip,
	fz_pixmap *dst, unsigned char *color, fz_solid_color_painter_t *fn, fz_overprint *eop)
{
	int e = 0;
	int y = gel->edges[0].y;
	int height;

	gel->alen = 0;

	/* Skip any lines before the clip region */
	if (y < clip->y0)
	{
		while (gel->alen > 0 || e < gel->len)
		{
			height = insert_active(ctx, gel, y, &e);
			y += height;
			if (y >= clip->y0)
			{
				y = clip->y0;
				break;
			}
		}
	}

	/* Now process as lines within the clip region */
	while (gel->alen > 0 || e < gel->len)
	{
		height = insert_active(ctx, gel, y, &e);

		if (gel->alen == 0)
			y += height;
		else
		{
			int h;
			if (height >= clip->y1 - y)
				height = clip->y1 - y;

			h = height;
			while (h--)
			{
				if (eofill)
					even_odd_sharp(ctx, gel, y, clip, dst, color, fn, eop);
				else
					non_zero_winding_sharp(ctx, gel, y, clip, dst, color, fn, eop);
				y++;
			}
		}
		if (y >= clip->y1)
			break;

		advance_active(ctx, gel, height);
	}
}

static void
fz_convert_gel(fz_context *ctx, fz_rasterizer *rast, int eofill, const fz_irect *clip, fz_pixmap *dst, unsigned char *color, fz_overprint *eop)
{
	fz_gel *gel = (fz_gel *)rast;

	sort_gel(ctx, gel);

	if (fz_aa_bits > 0)
	{
		void *fn;
		if (color)
			fn = (void *)fz_get_span_color_painter(dst->n, dst->alpha, color, eop);
		else
			fn = (void *)fz_get_span_painter(dst->alpha, 1, 0, 255, eop);
		if (fn == NULL)
			return;
		fz_scan_convert_aa(ctx, gel, eofill, clip, dst, color, fn, eop);
	}
	else
	{
		fz_solid_color_painter_t *fn = fz_get_solid_color_painter(dst->n, color, dst->alpha, eop);
		assert(fn);
		if (fn == NULL)
			return;
		fz_scan_convert_sharp(ctx, gel, eofill, clip, dst, color, (fz_solid_color_painter_t *)fn, eop);
	}
}

static const fz_rasterizer_fns gel_rasterizer =
{
	fz_drop_gel,
	fz_reset_gel,
	NULL, /* postindex */
	fz_insert_gel,
	fz_insert_gel_rect,
	NULL, /* gap */
	fz_convert_gel,
	fz_is_rect_gel,
	0 /* Not reusable */
};

fz_rasterizer *
fz_new_gel(fz_context *ctx)
{
	fz_gel *gel;

	gel = fz_new_derived_rasterizer(ctx, fz_gel, &gel_rasterizer);
	fz_try(ctx)
	{
		gel->edges = NULL;
		gel->cap = 512;
		gel->len = 0;
		gel->edges = Memento_label(fz_malloc_array(ctx, gel->cap, fz_edge), "gel_edges");

		gel->acap = 64;
		gel->alen = 0;
		gel->active = Memento_label(fz_malloc_array(ctx, gel->acap * 2, fz_edge*), "gel_active");
	}
	fz_catch(ctx)
	{
		fz_free(ctx, gel->edges);
		fz_free(ctx, gel);
		fz_rethrow(ctx);
	}

	return &gel->super;
}
