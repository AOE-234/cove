/* Cove: the loose marks of a page with large ones, see pdf-cove.h.
 *
 * MuPDF rounds small letters to a quarter of a pixel, measures edges on a grid
 * of 17 by 15, gives turned pictures hard edges, and rounds the colors of
 * gradients down. On a page whose large marks were drawn to finished pixels,
 * the few letters, shapes and small pictures around them are all that still
 * differs, so they are drawn that way too, once the page is recorded: this
 * device copies the list, and puts finished pixels in the place of such marks.
 *
 * Shapes painted one after the other, and the clips around them, wait for each
 * other and are measured together, so that no seams show between them. */

#include "mupdf/fitz.h"
#include "mupdf/pdf.h"

#include "pdf-cove.h"

#include <string.h>

/* A shape that waits, or a clip. */
typedef struct
{
	fz_path *path;
	fz_matrix ctm;
	int even_odd;
	fz_rect area; /* what the clips around it left of it */
	fz_rect scissor; /* of a clip */
	float color[3]; /* of a shape */
} waiting_path;

#define WAITING 32

typedef struct
{
	fz_device super;
	fz_device *to;
	fz_default_colorspaces *default_cs;
	int apart; /* inside this many tiles and masks, whose pixels are not the page's */
	fz_matrix masked; /* the last soft mask drawn here, while it lasts */
	int left; /* how much may still be drawn, in pixels */
	/* The last clips, which `to` does not know about yet, and what is painted
	 * inside of them, all of it within `area`. */
	waiting_path waiting[WAITING];
	int clips, count;
	fz_rect area;
	fz_color_params params;
} exact_device;

/* What a mark costs beside its own pixels. */
#define MARK 1000

/* How many times its pixels a page may have in marks. */
#define PAGES 8

/* Shapes of fewer pixels than this either way could disappear in a pile. */
#define THIN 0.125

/* A clip that the next device never hears of. */
#define LEFT_OUT 1

/* Lists of more bytes are left alone. */
#define LONGEST (1 << 20)

/* What the clips leave of `area`. */
static fz_rect
visible(fz_context *ctx, exact_device *dev, fz_rect area)
{
	return fz_intersect_rect(area, fz_device_current_scissor(ctx, &dev->super));
}

/* The pixels of a mark within `area`, in one color or many, if there is still time for them. */
static int
begin_mark(fz_context *ctx, exact_device *dev, fz_colorspace *cs, fz_color_params params, fz_rect area, fz_irect *box)
{
	int64_t cost;

	if (dev->apart > 0 || params.op || (cs && !pdf_cove_is_plain(ctx, dev->default_cs, cs)))
		return 0;
	*box = pdf_cove_visible_pixels(ctx, NULL, area);
	if (fz_is_empty_irect(*box))
		return 0;
	cost = (int64_t)(box->x1 - box->x0) * (box->y1 - box->y0) + MARK;
	if (cost > dev->left)
		return 0;
	dev->left -= cost;
	return 1;
}

static int
is_blank(const fz_pixmap *mask)
{
	size_t i, n = mask->h * (size_t)mask->stride;
	for (i = 0; i < n; i++)
		if (mask->samples[i])
			return 0;
	return 1;
}

static void
paint_mask(fz_context *ctx, exact_device *dev, fz_pixmap *mask, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	fz_pixmap *pix = pdf_cove_color_mask(ctx, mask, color, fz_colorspace_n(ctx, cs));

	fz_try(ctx)
		pdf_cove_fill_pixels(ctx, dev->to, pix, alpha, params);
	fz_always(ctx)
		fz_drop_pixmap(ctx, pix);
	fz_catch(ctx)
		fz_rethrow(ctx);
}

typedef struct
{
	fz_pixmap *mask;
	const fz_stroke_state *stroke;
	const double *to_pixels;
	int even_odd;
} outline;

static int
cover_fill(fz_context *ctx, void *arg, const fz_cove_path *steps)
{
	outline *o = arg;
	return ctx->cove_target->kernels->fill(steps, o->even_odd, o->mask->w, o->mask->h, o->mask->samples);
}

static int
cover_stroke(fz_context *ctx, void *arg, const fz_cove_path *steps)
{
	outline *o = arg;
	const fz_stroke_state *s = o->stroke;
	const fz_cove_pen pen = { s->linewidth, s->miterlimit, s->dash_phase, s->dash_cap, s->linejoin, s->dash_len, s->dash_list };
	return ctx->cove_target->kernels->stroke(steps, o->to_pixels, &pen, o->mask->w, o->mask->h, o->mask->samples);
}

/* How much of each pixel a path covers, or the line along it. NULL if that is
 * for MuPDF to draw. */
static fz_pixmap *
cover_path(fz_context *ctx, exact_device *dev, fz_rect area, const fz_path *path, int even_odd, const fz_stroke_state *stroke, fz_matrix ctm, fz_colorspace *cs, fz_color_params params)
{
	double m[6];
	outline o = { NULL, stroke, m, even_odd };
	fz_irect box;
	int done = 0;

	if (stroke && (stroke->linewidth <= 0 || stroke->dash_len < 0 || stroke->linejoin > FZ_LINEJOIN_BEVEL ||
		stroke->dash_cap > FZ_LINECAP_SQUARE || stroke->start_cap != stroke->dash_cap || stroke->end_cap != stroke->dash_cap))
		return 0;
	if (fz_cove_path_steps(path) > 1000)
		return 0;
	if (!begin_mark(ctx, dev, cs, params, area, &box))
		return 0;

	fz_var(o);
	fz_try(ctx)
	{
		pdf_cove_to_pixels(ctx, m, ctm, box);
		o.mask = fz_new_pixmap_with_bbox(ctx, NULL, box, NULL, 1);
		if (stroke)
		{
			static const double as_it_is[6] = { 1, 0, 0, 1, 0, 0 };
			done = pdf_cove_read_path(ctx, path, as_it_is, 0, cover_stroke, &o);
		}
		else
			done = pdf_cove_read_path(ctx, path, m, 0, cover_fill, &o);
	}
	fz_catch(ctx)
	{
		fz_drop_pixmap(ctx, o.mask);
		fz_rethrow(ctx);
	}
	/* MuPDF knows how to show what is too thin for this. */
	if (done && !is_blank(o.mask))
		return o.mask;
	fz_drop_pixmap(ctx, o.mask);
	return NULL;
}

static int
draw_path(fz_context *ctx, exact_device *dev, fz_rect area, const fz_path *path, int even_odd, const fz_stroke_state *stroke, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	fz_pixmap *mask = cover_path(ctx, dev, area, path, even_odd, stroke, ctm, cs, params);

	if (!mask)
		return 0;
	fz_try(ctx)
		paint_mask(ctx, dev, mask, cs, color, alpha, params);
	fz_always(ctx)
		fz_drop_pixmap(ctx, mask);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return 1;
}

/* Shapes and clips that wait */

typedef struct
{
	const exact_device *dev;
	fz_cove_top top;
	int next, count;
	fz_pixmap *pix;
	fz_cove_sheet sheets[WAITING];
} sheet_pile;

/* The paths of a pile stay in memory only as long as their readers run, so each
 * of these reads the next one. */
static int
draw_sheets(fz_context *ctx, void *arg, const fz_cove_path *steps)
{
	sheet_pile *pile = arg;
	const waiting_path *w;
	fz_cove_sheet *sheet;
	double m[6];

	if (steps)
		pile->sheets[pile->next++].path = *steps;
	if (pile->next == pile->count)
		return ctx->cove_target->kernels->pile(pile->sheets, pile->count, &pile->top, pile->pix->w, pile->pix->h, pile->pix->samples);
	w = &pile->dev->waiting[pile->next];
	sheet = &pile->sheets[pile->next];
	sheet->even_odd = w->even_odd;
	sheet->clip = pile->next < pile->dev->clips;
	memcpy(sheet->color, w->color, sizeof w->color);
	pdf_cove_to_pixels(ctx, m, w->ctm, fz_pixmap_bbox(ctx, pile->pix));
	return pdf_cove_read_path(ctx, w->path, m, 0, draw_sheets, pile);
}

/* Paints what waits within `area`, and on top of it a shading, or finished
 * pixels. */
static int
draw_waiting(fz_context *ctx, exact_device *dev, fz_rect area, const fz_cove_shading *shading, fz_matrix shading_ctm, const fz_pixmap *over, float alpha, fz_color_params params)
{
	sheet_pile pile = { dev, { shading }, 0, dev->count };
	fz_irect box;
	int done = 0;

	if (fz_is_empty_rect(area))
		return 1;
	if (!begin_mark(ctx, dev, NULL, params, area, &box))
		return 0;
	if (over)
	{
		pile.top.rgba = over->samples;
		pile.top.place = fz_translate_irect(fz_pixmap_bbox(ctx, over), -box.x0, -box.y0);
	}

	pile.pix = pdf_cove_new_pixels(ctx, box);
	fz_try(ctx)
	{
		pdf_cove_to_pixels(ctx, pile.top.to_pixels, shading_ctm, box);
		done = draw_sheets(ctx, &pile, NULL);
		if (done)
			pdf_cove_fill_pixels(ctx, dev->to, pile.pix, alpha, params);
	}
	fz_always(ctx)
		fz_drop_pixmap(ctx, pile.pix);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

static void
drop_shapes(fz_context *ctx, exact_device *dev)
{
	while (dev->count > dev->clips)
		fz_drop_path(ctx, dev->waiting[--dev->count].path);
}

/* Hands the clips that wait to the next device. */
static void
pass_clips(fz_context *ctx, exact_device *dev)
{
	const fz_irect page = ctx->cove_target->box;
	int i, n = dev->clips;

	/* Nobody waits for them any more, whatever happens. */
	dev->clips = dev->count = 0;
	for (i = 0; i < n; i++)
	{
		waiting_path *w = &dev->waiting[i];
		fz_pixmap *mask = cover_path(ctx, dev, w->area, w->path, w->even_odd, NULL, w->ctm, NULL, fz_default_color_params);
		fz_try(ctx)
			if (mask)
				pdf_cove_clip_pixels(ctx, dev->to, mask, w->scissor);
			else
				fz_clip_path(ctx, dev->to, w->path, w->even_odd, w->ctm, w->scissor);
		fz_always(ctx)
			fz_drop_pixmap(ctx, mask);
		fz_catch(ctx)
		{
			for (; i < n; i++)
				fz_drop_path(ctx, dev->waiting[i].path);
			fz_rethrow(ctx);
		}
		fz_drop_path(ctx, w->path);
	}
}

/* Paints the shapes that wait. */
static void
paint_waiting(fz_context *ctx, exact_device *dev)
{
	waiting_path shapes[WAITING];
	int i, from = dev->clips, n = dev->count - from;

	if (n == 0)
		return;
	if (dev->count > 1 && draw_waiting(ctx, dev, dev->area, NULL, fz_identity, NULL, 1, dev->params))
	{
		drop_shapes(ctx, dev);
		return;
	}
	memcpy(shapes, dev->waiting + from, n * sizeof *shapes);
	dev->count = from;
	fz_try(ctx)
	{
		pass_clips(ctx, dev);
		for (i = 0; i < n; i++)
			if (!draw_path(ctx, dev, shapes[i].area, shapes[i].path, shapes[i].even_odd, NULL, shapes[i].ctm, fz_device_rgb(ctx), shapes[i].color, 1, dev->params))
				fz_fill_path(ctx, dev->to, shapes[i].path, shapes[i].even_odd, shapes[i].ctm, fz_device_rgb(ctx), shapes[i].color, 1, dev->params);
	}
	fz_always(ctx)
		for (i = 0; i < n; i++)
			fz_drop_path(ctx, shapes[i].path);
	fz_catch(ctx)
		fz_rethrow(ctx);
}

/* The next device, once it knows everything. */
static fz_device *
settled(fz_context *ctx, exact_device *dev)
{
	paint_waiting(ctx, dev);
	pass_clips(ctx, dev);
	return dev->to;
}

static waiting_path *
wait_for_more(fz_context *ctx, exact_device *dev, fz_rect area, const fz_path *path, int even_odd, fz_matrix ctm)
{
	waiting_path *w = &dev->waiting[dev->count];
	w->area = area;
	w->path = fz_keep_path(ctx, path);
	w->ctm = ctm;
	w->even_odd = even_odd;
	dev->count++;
	return w;
}

/* Lets a shape wait. 0 if it has to be painted now, or is too thin. */
static int
wait_to_paint(fz_context *ctx, exact_device *dev, const fz_path *path, int even_odd, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	const double *m = ctx->cove_target->ctm;
	waiting_path *w;
	fz_rect area;
	int i;

	if (dev->apart > 0 || alpha != 1 || params.op || !pdf_cove_is_plain(ctx, dev->default_cs, cs) || fz_cove_path_steps(path) > 1000)
		return 0;
	area = fz_bound_path(ctx, path, NULL, ctm);
	if ((area.x1 - area.x0) * hypot(m[0], m[1]) < THIN || (area.y1 - area.y0) * hypot(m[2], m[3]) < THIN)
		return 0;
	area = visible(ctx, dev, area);
	if (fz_is_empty_rect(area))
		return 1;
	/* Shapes far from each other have nothing to do with each other. */
	if (dev->count == WAITING || (dev->count > dev->clips && dev->clips == 0 && fz_is_empty_rect(fz_intersect_rect(dev->area, area))))
		paint_waiting(ctx, dev);
	dev->area = dev->count > dev->clips ? fz_union_rect(dev->area, area) : area;
	dev->params = params;
	w = wait_for_more(ctx, dev, area, path, even_odd, ctm);
	for (i = 0; i < 3; i++)
		w->color[i] = fz_clamp(color[fz_colorspace_n(ctx, cs) == 1 ? 0 : i], 0, 1);
	return 1;
}

/* Adds a letter to the mask of its text. */
static int
draw_letter(fz_context *ctx, exact_device *dev, fz_font *font, int gid, fz_matrix trm, fz_matrix ctm, fz_pixmap *mask)
{
	fz_path *path = fz_outline_glyph(ctx, font, gid, trm);
	outline o = { NULL, NULL, NULL, 0 };
	fz_irect box;
	double m[6];
	int x, y, done = 0;

	if (!path)
		return 0;

	fz_var(o);
	fz_try(ctx)
	{
		box = pdf_cove_visible_pixels(ctx, &dev->super, fz_bound_path(ctx, path, NULL, ctm));
		box = fz_intersect_irect(box, fz_pixmap_bbox(ctx, mask));
		if (fz_is_empty_irect(box))
			done = 1;
		else
		{
			pdf_cove_to_pixels(ctx, m, ctm, box);
			o.mask = fz_new_pixmap_with_bbox(ctx, NULL, box, NULL, 1);
			done = pdf_cove_read_path(ctx, path, m, 0, cover_fill, &o);
		}
		for (y = 0; o.mask && done && y < o.mask->h; y++)
		{
			const unsigned char *from = o.mask->samples + y * (size_t)o.mask->stride;
			unsigned char *to = mask->samples + (box.y0 + y - mask->y) * (size_t)mask->stride + (box.x0 - mask->x);
			for (x = 0; x < o.mask->w; x++)
				to[x] = 255 - fz_mul255(255 - to[x], 255 - from[x]);
		}
	}
	fz_always(ctx)
	{
		fz_drop_path(ctx, path);
		fz_drop_pixmap(ctx, o.mask);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

static int
draw_text(fz_context *ctx, exact_device *dev, const fz_text *text, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	const fz_text_span *span;
	fz_pixmap *mask = NULL;
	fz_irect box;
	int i, letters = 0, done = 1;

	for (span = text->head; span; span = span->next)
	{
		if (fz_font_t3_procs(ctx, span->font))
			return 0;
		letters += span->len;
	}
	if (letters > dev->left / MARK || !begin_mark(ctx, dev, cs, params, visible(ctx, dev, fz_bound_text(ctx, text, NULL, ctm)), &box))
		return 0;
	dev->left -= letters * MARK;

	fz_var(mask);
	fz_try(ctx)
	{
		mask = fz_new_pixmap_with_bbox(ctx, NULL, box, NULL, 1);
		fz_clear_pixmap(ctx, mask);
		for (span = text->head; span && done; span = span->next)
		{
			fz_matrix trm = span->trm;
			for (i = 0; i < span->len && done; i++)
			{
				if (span->items[i].gid < 0)
					continue;
				trm.e = span->items[i].x;
				trm.f = span->items[i].y;
				done = draw_letter(ctx, dev, span->font, span->items[i].gid, trm, ctm, mask);
			}
		}
		if (done && !is_blank(mask))
			paint_mask(ctx, dev, mask, cs, color, alpha, params);
		else
			done = 0;
	}
	fz_always(ctx)
		fz_drop_pixmap(ctx, mask);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

/* Pictures */

/* Whether a picture is turned and not drawn smaller. MuPDF fits the others to
 * whole pixels, so that no seams show between the parts of one. */
static int
is_turned(const fz_image *image, const double *m)
{
	return fabs(m[0] * m[3] - m[1] * m[2]) > 1 && (m[0] != 0 || m[3] != 0) && (m[1] != 0 || m[2] != 0) &&
		hypot(m[0], m[1]) >= image->w && hypot(m[2], m[3]) >= image->h;
}

/* The pixels of the page that a picture touches, and how much of each. */
static fz_pixmap *
cover_picture(fz_context *ctx, fz_irect box, const double *m)
{
	double corners[8] = { m[4], m[5], m[4] + m[0], m[5] + m[1], m[4] + m[0] + m[2], m[5] + m[1] + m[3], m[4] + m[2], m[5] + m[3] };
	const fz_cove_path square = { "mlllh", 5, corners, 8 };
	fz_pixmap *mask = fz_new_pixmap_with_bbox(ctx, NULL, box, NULL, 1);

	if (ctx->cove_target->kernels->fill(&square, 0, mask->w, mask->h, mask->samples))
		return mask;
	fz_drop_pixmap(ctx, mask);
	return NULL;
}

/* The place of a pixel's center in a picture, between the four samples from
 * `x`, `y` on, in steps of 1/256. */
typedef struct
{
	int x, y, across, down;
} spot;

static void
find_step(double at, int n, int *sample, int *part)
{
	int v = fz_clampd(at * n - 0.5, 0, n - 1) * 256 + 0.5;
	*sample = fz_mini(v >> 8, fz_maxi(n - 2, 0));
	*part = v - (*sample << 8);
}

static spot
find_spot(const double *back, int x, int y, const fz_pixmap *pix)
{
	spot s;
	find_step(back[0] * (x + 0.5) + back[2] * (y + 0.5) + back[4], pix->w, &s.x, &s.across);
	find_step(back[1] * (x + 0.5) + back[3] * (y + 0.5) + back[5], pix->h, &s.y, &s.down);
	return s;
}

static int
sample_at(const fz_pixmap *pix, const spot *s, int k)
{
	const unsigned char *p = pix->samples + s->y * (size_t)pix->stride + s->x * (size_t)pix->n + k;
	int right = pix->w > 1 ? pix->n : 0;
	ptrdiff_t down = pix->h > 1 ? pix->stride : 0;
	int above = p[0] * (256 - s->across) + p[right] * s->across;
	int below = p[down] * (256 - s->across) + p[down + right] * s->across;
	return (above * (256 - s->down) + below * s->down + 32768) >> 16;
}

/* A turned picture, `inside` a mask of the same shape or not. */
static int
draw_picture(fz_context *ctx, exact_device *dev, fz_image *image, fz_matrix ctm, float alpha, fz_color_params params)
{
	int inside = !memcmp(&dev->masked, &ctm, sizeof ctm);
	fz_pixmap *from = NULL, *mask = NULL, *pix = NULL;
	fz_irect box;
	double m[6], back[6];
	int x, y, k, done = 0;

	pdf_cove_to_pixels(ctx, m, ctm, fz_empty_irect);
	if (!is_turned(image, m) || image->use_colorkey || !begin_mark(ctx, dev, NULL, params, visible(ctx, dev, fz_transform_rect(fz_unit_rect, ctm)), &box))
		return 0;

	fz_var(from);
	fz_var(mask);
	fz_var(pix);
	fz_try(ctx)
	{
		from = fz_get_pixmap_from_image(ctx, image, NULL, NULL, NULL, NULL);
		if (fz_colorspace_is_indexed(ctx, from->colorspace))
		{
			pix = fz_convert_indexed_pixmap_to_base(ctx, from);
			fz_drop_pixmap(ctx, from);
			from = pix;
			pix = NULL;
		}
		pdf_cove_to_pixels(ctx, m, ctm, box);
		if (!from->alpha && !from->s && pdf_cove_is_plain(ctx, dev->default_cs, from->colorspace) && pdf_cove_invert(back, m))
			mask = cover_picture(ctx, box, m);
		if (mask)
		{
			pix = pdf_cove_new_pixels(ctx, box);
			for (y = 0; y < pix->h; y++)
			{
				const unsigned char *cover = mask->samples + y * (size_t)mask->stride;
				unsigned char *to = pix->samples + y * (size_t)pix->stride;
				for (x = 0; x < pix->w; x++, to += 4)
				{
					int a = inside && cover[x] ? 255 : cover[x];
					spot s;
					if (!a)
						continue;
					s = find_spot(back, x, y, from);
					for (k = 0; k < 3; k++)
						to[k] = fz_mul255(sample_at(from, &s, from->n == 1 ? 0 : k), a);
					to[3] = a;
				}
			}
			pdf_cove_fill_pixels(ctx, dev->to, pix, alpha, params);
			done = 1;
		}
	}
	fz_always(ctx)
	{
		fz_drop_pixmap(ctx, from);
		fz_drop_pixmap(ctx, mask);
		fz_drop_pixmap(ctx, pix);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

/* A soft mask in the shape of a turned picture. */
static int
clip_picture(fz_context *ctx, exact_device *dev, fz_image *image, fz_matrix ctm, fz_rect scissor)
{
	fz_pixmap *from = NULL, *mask = NULL;
	fz_irect box;
	double m[6], back[6];
	int x, y, done = 0;

	pdf_cove_to_pixels(ctx, m, ctm, fz_empty_irect);
	if (!is_turned(image, m) || image->imagemask || image->n != 1 || image->use_colorkey ||
		!begin_mark(ctx, dev, NULL, fz_default_color_params, visible(ctx, dev, fz_transform_rect(fz_unit_rect, ctm)), &box))
		return 0;

	fz_var(from);
	fz_var(mask);
	fz_try(ctx)
	{
		from = fz_get_pixmap_mask_from_image(ctx, image, NULL, NULL, NULL, NULL, 0);
		pdf_cove_to_pixels(ctx, m, ctm, box);
		if (from->n == 1 && pdf_cove_invert(back, m))
			mask = cover_picture(ctx, box, m);
		if (mask)
		{
			for (y = 0; y < mask->h; y++)
			{
				unsigned char *to = mask->samples + y * (size_t)mask->stride;
				for (x = 0; x < mask->w; x++)
				{
					spot s;
					if (!to[x])
						continue;
					s = find_spot(back, x, y, from);
					to[x] = fz_mul255(sample_at(from, &s, 0), to[x]);
				}
			}
			pdf_cove_clip_pixels(ctx, dev->to, mask, scissor);
			dev->masked = ctm;
			done = 1;
		}
	}
	fz_always(ctx)
	{
		fz_drop_pixmap(ctx, from);
		fz_drop_pixmap(ctx, mask);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

/* The marks that may be drawn here */

static void
exact_fill_path(fz_context *ctx, fz_device *dev_, const fz_path *path, int even_odd, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	exact_device *dev = (exact_device *)dev_;
	if (wait_to_paint(ctx, dev, path, even_odd, ctm, cs, color, alpha, params))
		return;
	settled(ctx, dev);
	if (!draw_path(ctx, dev, visible(ctx, dev, fz_bound_path(ctx, path, NULL, ctm)), path, even_odd, NULL, ctm, cs, color, alpha, params))
		fz_fill_path(ctx, dev->to, path, even_odd, ctm, cs, color, alpha, params);
}

static void
exact_stroke_path(fz_context *ctx, fz_device *dev_, const fz_path *path, const fz_stroke_state *stroke, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	exact_device *dev = (exact_device *)dev_;
	settled(ctx, dev);
	if (!draw_path(ctx, dev, visible(ctx, dev, fz_bound_path(ctx, path, stroke, ctm)), path, 0, stroke, ctm, cs, color, alpha, params))
		fz_stroke_path(ctx, dev->to, path, stroke, ctm, cs, color, alpha, params);
}

static void
exact_fill_text(fz_context *ctx, fz_device *dev_, const fz_text *text, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	exact_device *dev = (exact_device *)dev_;
	settled(ctx, dev);
	if (!draw_text(ctx, dev, text, ctm, cs, color, alpha, params))
		fz_fill_text(ctx, dev->to, text, ctm, cs, color, alpha, params);
}

static void
exact_fill_image(fz_context *ctx, fz_device *dev_, fz_image *image, fz_matrix ctm, float alpha, fz_color_params params)
{
	exact_device *dev = (exact_device *)dev_;
	fz_rect area = visible(ctx, dev, fz_transform_rect(fz_unit_rect, ctm));
	if (dev->count > dev->clips)
		area = fz_union_rect(area, dev->area);
	if (image->cove_exact && dev->clips > 0 && alpha == 1 && draw_waiting(ctx, dev, area, NULL, fz_identity,
		fz_pixmap_image_tile(ctx, (fz_pixmap_image *)image), 1, params))
	{
		drop_shapes(ctx, dev);
		return;
	}
	settled(ctx, dev);
	if (image->cove_exact || !draw_picture(ctx, dev, image, ctm, alpha, params))
		fz_fill_image(ctx, dev->to, image, ctm, alpha, params);
}

static void
exact_clip_image_mask(fz_context *ctx, fz_device *dev_, fz_image *image, fz_matrix ctm, fz_rect scissor)
{
	exact_device *dev = (exact_device *)dev_;
	settled(ctx, dev);
	if (!clip_picture(ctx, dev, image, ctm, scissor))
		fz_clip_image_mask(ctx, dev->to, image, ctm, scissor);
}

/* Whether an upright clip leaves everything of the page that is still there.
 * Forms and tiled drawings often come with one. */
static int
cuts_nothing(fz_context *ctx, exact_device *dev, const fz_path *path, fz_matrix ctm)
{
	const fz_cove_target *target = ctx->cove_target;
	const double *m = target->ctm;
	fz_matrix to = fz_make_matrix(m[0], m[1], m[2], m[3], m[4], m[5]);
	fz_rect rect, rest = fz_rect_from_irect(target->box);

	if (dev->apart > 0 || !fz_path_is_rect(ctx, path, fz_concat(ctm, to)))
		return 0;
	rect = fz_transform_rect(fz_bound_path(ctx, path, NULL, ctm), to);
	if (dev->super.container_len > 1)
		rest = fz_intersect_rect(rest, fz_transform_rect(dev->super.container[dev->super.container_len - 2].scissor, to));
	return fz_is_rect_inside_rect(rest, rect);
}

static void
exact_clip_path(fz_context *ctx, fz_device *dev_, const fz_path *path, int even_odd, fz_matrix ctm, fz_rect scissor)
{
	exact_device *dev = (exact_device *)dev_;
	if (cuts_nothing(ctx, dev, path, ctm))
	{
		dev->super.container[dev->super.container_len - 1].user = LEFT_OUT;
		return;
	}
	paint_waiting(ctx, dev);
	if (dev->clips == WAITING / 2)
		pass_clips(ctx, dev);
	if (dev->apart > 0 || fz_cove_path_steps(path) > 1000)
		fz_clip_path(ctx, settled(ctx, dev), path, even_odd, ctm, scissor);
	else
	{
		wait_for_more(ctx, dev, visible(ctx, dev, fz_infinite_rect), path, even_odd, ctm)->scissor = scissor;
		dev->clips = dev->count;
	}
}

static void
exact_pop_clip(fz_context *ctx, fz_device *dev_)
{
	exact_device *dev = (exact_device *)dev_;
	if (dev->super.container[dev->super.container_len].user == LEFT_OUT)
		return;
	paint_waiting(ctx, dev);
	dev->masked = fz_make_matrix(0, 0, 0, 0, 0, 0);
	if (dev->clips > 0)
	{
		dev->count = --dev->clips;
		fz_drop_path(ctx, dev->waiting[dev->count].path);
	}
	else
		fz_pop_clip(ctx, dev->to);
}

static void
exact_fill_shade(fz_context *ctx, fz_device *dev_, fz_shade *shade, fz_matrix ctm, float alpha, fz_color_params params)
{
	exact_device *dev = (exact_device *)dev_;
	fz_cove_shading gradient;
	paint_waiting(ctx, dev);
	if (!pdf_cove_read_gradient(ctx, dev->default_cs, shade, &gradient) ||
		!draw_waiting(ctx, dev, visible(ctx, dev, fz_infinite_rect), &gradient, fz_concat(shade->matrix, ctm), NULL, alpha, params))
		fz_fill_shade(ctx, settled(ctx, dev), shade, ctm, alpha, params);
}

/* Everything else goes on as it is */

#define TO settled(ctx, (exact_device *)dev)

static void
copy_clip_stroke_path(fz_context *ctx, fz_device *dev, const fz_path *path, const fz_stroke_state *stroke, fz_matrix ctm, fz_rect scissor)
{
	fz_clip_stroke_path(ctx, TO, path, stroke, ctm, scissor);
}

static void
copy_stroke_text(fz_context *ctx, fz_device *dev, const fz_text *text, const fz_stroke_state *stroke, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	fz_stroke_text(ctx, TO, text, stroke, ctm, cs, color, alpha, params);
}

static void
copy_clip_text(fz_context *ctx, fz_device *dev, const fz_text *text, fz_matrix ctm, fz_rect scissor)
{
	fz_clip_text(ctx, TO, text, ctm, scissor);
}

static void
copy_clip_stroke_text(fz_context *ctx, fz_device *dev, const fz_text *text, const fz_stroke_state *stroke, fz_matrix ctm, fz_rect scissor)
{
	fz_clip_stroke_text(ctx, TO, text, stroke, ctm, scissor);
}

static void
copy_ignore_text(fz_context *ctx, fz_device *dev, const fz_text *text, fz_matrix ctm)
{
	fz_ignore_text(ctx, TO, text, ctm);
}

static void
copy_fill_image_mask(fz_context *ctx, fz_device *dev, fz_image *image, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	fz_fill_image_mask(ctx, TO, image, ctm, cs, color, alpha, params);
}

static void
copy_begin_mask(fz_context *ctx, fz_device *dev, fz_rect area, int luminosity, fz_colorspace *cs, const float *color, fz_color_params params)
{
	fz_device *to = TO;
	((exact_device *)dev)->apart++;
	fz_begin_mask(ctx, to, area, luminosity, cs, color, params);
}

static void
copy_end_mask(fz_context *ctx, fz_device *dev, fz_function *function)
{
	((exact_device *)dev)->apart--;
	fz_end_mask_tr(ctx, TO, function);
}

static void
copy_begin_group(fz_context *ctx, fz_device *dev, fz_rect area, fz_colorspace *cs, int isolated, int knockout, int blendmode, float alpha)
{
	fz_begin_group(ctx, TO, area, cs, isolated, knockout, blendmode, alpha);
}

static void
copy_end_group(fz_context *ctx, fz_device *dev)
{
	fz_end_group(ctx, TO);
}

static int
copy_begin_tile(fz_context *ctx, fz_device *dev, fz_rect area, fz_rect view, float xstep, float ystep, fz_matrix ctm, int id, int doc_id)
{
	fz_device *to = TO;
	((exact_device *)dev)->apart++;
	return fz_begin_tile_tid(ctx, to, area, view, xstep, ystep, ctm, id, doc_id);
}

static void
copy_end_tile(fz_context *ctx, fz_device *dev)
{
	((exact_device *)dev)->apart--;
	fz_end_tile(ctx, TO);
}

static void
copy_render_flags(fz_context *ctx, fz_device *dev, int set, int clear)
{
	fz_render_flags(ctx, TO, set, clear);
}

static void
copy_set_default_colorspaces(fz_context *ctx, fz_device *dev_, fz_default_colorspaces *default_cs)
{
	exact_device *dev = (exact_device *)dev_;
	settled(ctx, dev);
	fz_drop_default_colorspaces(ctx, dev->default_cs);
	dev->default_cs = fz_keep_default_colorspaces(ctx, default_cs);
	fz_set_default_colorspaces(ctx, dev->to, default_cs);
}

static void
copy_begin_layer(fz_context *ctx, fz_device *dev, const char *name)
{
	fz_begin_layer(ctx, TO, name);
}

static void
copy_end_layer(fz_context *ctx, fz_device *dev)
{
	fz_end_layer(ctx, TO);
}

static void
copy_begin_structure(fz_context *ctx, fz_device *dev, fz_structure standard, const char *raw, int idx)
{
	fz_begin_structure(ctx, TO, standard, raw, idx);
}

static void
copy_end_structure(fz_context *ctx, fz_device *dev)
{
	fz_end_structure(ctx, TO);
}

static void
copy_begin_metatext(fz_context *ctx, fz_device *dev, fz_metatext meta, const char *text)
{
	fz_begin_metatext(ctx, TO, meta, text);
}

static void
copy_end_metatext(fz_context *ctx, fz_device *dev)
{
	fz_end_metatext(ctx, TO);
}

static void
exact_close_device(fz_context *ctx, fz_device *dev)
{
	paint_waiting(ctx, (exact_device *)dev);
}

static void
exact_drop_device(fz_context *ctx, fz_device *dev_)
{
	exact_device *dev = (exact_device *)dev_;
	dev->clips = 0;
	drop_shapes(ctx, dev);
	fz_drop_default_colorspaces(ctx, dev->default_cs);
}

static fz_device *
new_exact_device(fz_context *ctx, fz_device *to)
{
	exact_device *dev = fz_new_derived_device(ctx, exact_device);
	const fz_irect box = ctx->cove_target->box;

	dev->to = to;
	dev->left = PAGES * fz_mini64(fz_irect_width(box) * (int64_t)fz_irect_height(box), 1 << 20);

	dev->super.close_device = exact_close_device;
	dev->super.drop_device = exact_drop_device;
	dev->super.fill_path = exact_fill_path;
	dev->super.stroke_path = exact_stroke_path;
	dev->super.fill_text = exact_fill_text;
	dev->super.clip_path = exact_clip_path;
	dev->super.clip_stroke_path = copy_clip_stroke_path;
	dev->super.stroke_text = copy_stroke_text;
	dev->super.clip_text = copy_clip_text;
	dev->super.clip_stroke_text = copy_clip_stroke_text;
	dev->super.ignore_text = copy_ignore_text;
	dev->super.fill_shade = exact_fill_shade;
	dev->super.fill_image = exact_fill_image;
	dev->super.fill_image_mask = copy_fill_image_mask;
	dev->super.clip_image_mask = exact_clip_image_mask;
	dev->super.pop_clip = exact_pop_clip;
	dev->super.begin_mask = copy_begin_mask;
	dev->super.end_mask = copy_end_mask;
	dev->super.begin_group = copy_begin_group;
	dev->super.end_group = copy_end_group;
	dev->super.begin_tile = copy_begin_tile;
	dev->super.end_tile = copy_end_tile;
	dev->super.render_flags = copy_render_flags;
	dev->super.set_default_colorspaces = copy_set_default_colorspaces;
	dev->super.begin_layer = copy_begin_layer;
	dev->super.end_layer = copy_end_layer;
	dev->super.begin_structure = copy_begin_structure;
	dev->super.end_structure = copy_end_structure;
	dev->super.begin_metatext = copy_begin_metatext;
	dev->super.end_metatext = copy_end_metatext;
	return &dev->super;
}

fz_display_list *
pdf_cove_draw_loose_marks(fz_context *ctx, fz_display_list *list)
{
	fz_display_list *copy = NULL;
	fz_device *to = NULL, *dev = NULL;

	if (!ctx->cove_target->finished || fz_cove_list_size(list) > LONGEST)
		return list;

	fz_var(copy);
	fz_var(to);
	fz_var(dev);
	fz_try(ctx)
	{
		copy = fz_new_display_list(ctx, fz_bound_display_list(ctx, list));
		to = fz_new_list_device(ctx, copy);
		dev = new_exact_device(ctx, to);
		fz_run_display_list(ctx, list, dev, fz_identity, fz_infinite_rect, NULL);
		fz_close_device(ctx, dev);
		fz_close_device(ctx, to);
	}
	fz_always(ctx)
	{
		fz_drop_device(ctx, dev);
		fz_drop_device(ctx, to);
	}
	fz_catch(ctx)
	{
		fz_drop_display_list(ctx, copy);
		fz_rethrow(ctx);
	}
	fz_drop_display_list(ctx, list);
	return copy;
}
