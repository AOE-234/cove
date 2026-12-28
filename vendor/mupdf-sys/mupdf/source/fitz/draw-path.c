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

#include <math.h>
#include <float.h>
#include <assert.h>

#define MAX_DEPTH 8

/*
	When stroking/filling, we now label the edges as we emit them.

	For filling, we walk the outline of the shape in order, so everything
	is labelled as '0'.

	For stroking, we walk up both sides of the stroke at once; the forward
	side (0), and the reverse side (1). When we get to the top, either
	both sides join back to where they started, or we cap them.

	The start cap is labelled 2, the end cap is labelled 0.

	These labels are ignored for edge based rasterization, but are required
	for edgebuffer based rasterization.

	Consider the following simplified ascii art diagram of a stroke from
	left to right with 3 sections.

	|            0           0           0
	|      +----->-----+----->-----+----->-----+
	|      |                                   |
	|      ^ 2   A           B           C     v 0
	|      |                                   |
	|      +-----<-----+-----<-----+-----<-----+
	|            1           1           1

	Edge 0 is sent in order (the top edge of A then B then C, left to right
	in the above diagram). Edge 1 is sent in reverse order (the bottom edge
	of A then B then C, still left to right in the above diagram, even though
	the sense of the line is right to left).

	Finally any caps required are sent, 0 and 2.

	It would be nicer if we could roll edge 2 into edge 1, but to do that
	we'd need to know in advance if a stroke was closed or not, so we have
	special case code in the edgebuffer based rasterizer to cope with this.
*/

static void
line(fz_context *ctx, fz_rasterizer *rast, fz_matrix ctm, float x0, float y0, float x1, float y1)
{
	float tx0 = ctm.a * x0 + ctm.c * y0 + ctm.e;
	float ty0 = ctm.b * x0 + ctm.d * y0 + ctm.f;
	float tx1 = ctm.a * x1 + ctm.c * y1 + ctm.e;
	float ty1 = ctm.b * x1 + ctm.d * y1 + ctm.f;
	fz_insert_rasterizer(ctx, rast, tx0, ty0, tx1, ty1, 0);
}

typedef struct
{
	fz_rasterizer *rast;
	fz_matrix ctm;
	float flatness;
	fz_point b;
	fz_point c;
}
flatten_arg;

/* Cove: whether a curve is wholly above or below what is drawn, so that it need
 * not be cut into lines. A page is drawn in strips, and each of its curves is
 * in few of them. A curve stays between its points, but for the rounding: that
 * is less than a line of samples while the numbers are not large. */
static int
is_beside_strip(fz_context *ctx, const flatten_arg *arg, const fz_point *p, int n)
{
	const fz_matrix m = arg->ctm;
	const int vscale = fz_rasterizer_aa_vscale(arg->rast);
	const float first = m.b * p[0].x + m.d * p[0].y + m.f;
	const float last = m.b * p[n-1].x + m.d * p[n-1].y + m.f;
	float top = first, bottom = first, size = 0;
	int i;

	for (i = 0; i < n; i++)
	{
		float y = m.b * p[i].x + m.d * p[i].y + m.f;
		top = fz_min(top, y);
		bottom = fz_max(bottom, y);
		size += fabsf(m.b * p[i].x) + fabsf(m.d * p[i].y);
	}
	if (!((size + fabsf(m.f)) * vscale < 5e5f))
		return 0;
	if (!(bottom * vscale + 1 < arg->rast->clip.y0 || top * vscale - 1 > arg->rast->clip.y1))
		return 0;
	return fz_skip_gel_edge(ctx, arg->rast, first, last);
}

static inline fz_point
sum(fz_point a, fz_point b)
{
	return fz_make_point(a.x + b.x, a.y + b.y);
}

static inline fz_point
times(fz_point a, float t)
{
	return fz_make_point(a.x * t, a.y * t);
}

static inline float
farthest(fz_point a, fz_point b)
{
	return fz_max(fz_abs(a.x - b.x), fz_abs(a.y - b.y));
}

/* The large parts of a curve can be beside the strip too. */
#define LARGE_PARTS 3

static void
bezier(fz_context *ctx, const flatten_arg *arg, fz_point a, fz_point b, fz_point c, fz_point d, int depth)
{
	fz_point ab, bc, cd, abc, bcd, abcd;

	/* termination check */
	if (fz_max(farthest(a, b), farthest(d, c)) < arg->flatness || depth >= MAX_DEPTH)
	{
		line(ctx, arg->rast, arg->ctm, a.x, a.y, d.x, d.y);
		return;
	}
	if (depth < LARGE_PARTS)
	{
		const fz_point points[4] = { a, b, c, d };
		if (is_beside_strip(ctx, arg, points, 4))
			return;
	}

	ab = sum(a, b);
	bc = sum(b, c);
	cd = sum(c, d);
	abc = sum(ab, bc);
	bcd = sum(bc, cd);
	abcd = times(sum(abc, bcd), 0.125f);

	bezier(ctx, arg, a, times(ab, 0.5f), times(abc, 0.25f), abcd, depth + 1);
	bezier(ctx, arg, abcd, times(bcd, 0.25f), times(cd, 0.5f), d, depth + 1);
}

/* AIX uses 'quad' as a definition, so we can't use that here. */
static void
quadratic(fz_context *ctx, const flatten_arg *arg, fz_point a, fz_point b, fz_point c, int depth)
{
	fz_point ab, bc, abc;

	/* termination check */
	if (fz_max(farthest(a, b), farthest(c, b)) < arg->flatness || depth >= MAX_DEPTH)
	{
		line(ctx, arg->rast, arg->ctm, a.x, a.y, c.x, c.y);
		return;
	}
	if (depth < LARGE_PARTS)
	{
		const fz_point points[3] = { a, b, c };
		if (is_beside_strip(ctx, arg, points, 3))
			return;
	}

	ab = sum(a, b);
	bc = sum(b, c);
	abc = times(sum(ab, bc), 0.25f);

	quadratic(ctx, arg, a, times(ab, 0.5f), abc, depth + 1);
	quadratic(ctx, arg, abc, times(bc, 0.5f), c, depth + 1);
}

static void
flatten_moveto(fz_context *ctx, void *arg_, float x, float y)
{
	flatten_arg *arg = (flatten_arg *)arg_;

	/* implicit closepath before moveto */
	if (arg->c.x != arg->b.x || arg->c.y != arg->b.y)
		line(ctx, arg->rast, arg->ctm, arg->c.x, arg->c.y, arg->b.x, arg->b.y);
	arg->c.x = arg->b.x = x;
	arg->c.y = arg->b.y = y;

	fz_gap_rasterizer(ctx, arg->rast);
}

static void
flatten_lineto(fz_context *ctx, void *arg_, float x, float y)
{
	flatten_arg *arg = (flatten_arg *)arg_;

	line(ctx, arg->rast, arg->ctm, arg->c.x, arg->c.y, x, y);
	arg->c.x = x;
	arg->c.y = y;
}

static void
flatten_curveto(fz_context *ctx, void *arg_, float x1, float y1, float x2, float y2, float x3, float y3)
{
	flatten_arg *arg = (flatten_arg *)arg_;
	const fz_point end = { x3, y3 };

	bezier(ctx, arg, arg->c, fz_make_point(x1, y1), fz_make_point(x2, y2), end, 0);
	arg->c = end;
}

static void
flatten_quadto(fz_context *ctx, void *arg_, float x1, float y1, float x2, float y2)
{
	flatten_arg *arg = (flatten_arg *)arg_;
	const fz_point end = { x2, y2 };

	quadratic(ctx, arg, arg->c, fz_make_point(x1, y1), end, 0);
	arg->c = end;
}

static void
flatten_close(fz_context *ctx, void *arg_)
{
	flatten_arg *arg = (flatten_arg *)arg_;

	line(ctx, arg->rast, arg->ctm, arg->c.x, arg->c.y, arg->b.x, arg->b.y);
	arg->c.x = arg->b.x;
	arg->c.y = arg->b.y;
}

static void
flatten_rectto(fz_context *ctx, void *arg_, float x0, float y0, float x1, float y1)
{
	flatten_arg *arg = (flatten_arg *)arg_;
	fz_matrix ctm = arg->ctm;

	flatten_moveto(ctx, arg_, x0, y0);

	if (fz_antidropout_rasterizer(ctx, arg->rast))
	{
		/* In the case where we have an axis aligned rectangle, do some
		 * horrid antidropout stuff. */
		if (ctm.b == 0 && ctm.c == 0)
		{
			float tx0 = ctm.a * x0 + ctm.e;
			float ty0 = ctm.d * y0 + ctm.f;
			float tx1 = ctm.a * x1 + ctm.e;
			float ty1 = ctm.d * y1 + ctm.f;
			fz_insert_rasterizer_rect(ctx, arg->rast, tx0, ty0, tx1, ty1);
			return;
		}
		else if (ctm.a == 0 && ctm.d == 0)
		{
			float tx0 = ctm.c * y0 + ctm.e;
			float ty0 = ctm.b * x0 + ctm.f;
			float tx1 = ctm.c * y1 + ctm.e;
			float ty1 = ctm.b * x1 + ctm.f;
			fz_insert_rasterizer_rect(ctx, arg->rast, tx0, ty1, tx1, ty0);
			return;
		}
	}

	flatten_lineto(ctx, arg_, x1, y0);
	flatten_lineto(ctx, arg_, x1, y1);
	flatten_lineto(ctx, arg_, x0, y1);
	flatten_close(ctx, arg_);
}

static const fz_path_walker flatten_proc =
{
	flatten_moveto,
	flatten_lineto,
	flatten_curveto,
	flatten_close,
	flatten_quadto,
	NULL,
	NULL,
	flatten_rectto
};

static int
do_flatten_fill(fz_context *ctx, fz_rasterizer *rast, const fz_path *path, fz_matrix ctm, float flatness)
{
	flatten_arg arg;

	arg.rast = rast;
	arg.ctm = ctm;
	arg.flatness = flatness;
	arg.b.x = arg.b.y = arg.c.x = arg.c.y = 0;

	fz_walk_path(ctx, path, &flatten_proc, &arg);
	if (arg.c.x != arg.b.x || arg.c.y != arg.b.y)
		line(ctx, rast, ctm, arg.c.x, arg.c.y, arg.b.x, arg.b.y);

	fz_gap_rasterizer(ctx, rast);

	return fz_is_empty_irect(fz_bound_rasterizer(ctx, rast));
}

int
fz_flatten_fill_path(fz_context *ctx, fz_rasterizer *rast, const fz_path *path, fz_matrix ctm, float flatness, fz_irect scissor, fz_irect *bbox)
{
	int empty;
	fz_irect local_bbox;
	if (!bbox)
		bbox = &local_bbox;

	/* If we're given an empty scissor, sanitize it. This makes life easier
	 * down the line. */
	if (fz_is_empty_irect(scissor))
		scissor.x1 = scissor.x0, scissor.y1 = scissor.y0;

	if (fz_reset_rasterizer(ctx, rast, scissor))
	{
		empty = do_flatten_fill(ctx, rast, path, ctm, flatness);
		if (empty)
			return *bbox = fz_empty_irect, 1;
		fz_postindex_rasterizer(ctx, rast);
	}

	empty = do_flatten_fill(ctx, rast, path, ctm, flatness);
	if (empty)
		return *bbox = fz_empty_irect, 1;

	*bbox = fz_intersect_irect(scissor, fz_bound_rasterizer(ctx, rast));
	return fz_is_empty_irect(*bbox);
}

typedef struct sctx
{
	fz_rasterizer *rast;
	fz_matrix ctm;
	float flatness;
	const fz_stroke_state *stroke;

	int linejoin;
	float linewidth;
	float miterlimit;
	fz_point beg[2];
	fz_point seg[2];
	int sn;
	int not_just_moves;
	int from_bezier;
	fz_point cur;
	float top, bottom; /* Cove: see beside */

	fz_rect rect;
	const float *dash_list;
	float dash_phase;
	int dash_len;
	int dash_turn; /* after this many lengths the pattern repeats */
	double dash_period; /* and these are as long as this */
	int toggle, cap;
	int offset;
	float phase;
	fz_point dash_cur;
	fz_point dash_beg;

	float dirn_x;
	float dirn_y;
} sctx;

static void
fz_add_line(fz_context *ctx, sctx *s, float x0, float y0, float x1, float y1, int rev)
{
	float tx0 = s->ctm.a * x0 + s->ctm.c * y0 + s->ctm.e;
	float ty0 = s->ctm.b * x0 + s->ctm.d * y0 + s->ctm.f;
	float tx1 = s->ctm.a * x1 + s->ctm.c * y1 + s->ctm.e;
	float ty1 = s->ctm.b * x1 + s->ctm.d * y1 + s->ctm.f;

	fz_insert_rasterizer(ctx, s->rast, tx0, ty0, tx1, ty1, rev);
}

static void
fz_add_horiz_rect(fz_context *ctx, sctx *s, float x0, float y0, float x1, float y1)
{
	if (fz_antidropout_rasterizer(ctx, s->rast)) {
		if (s->ctm.b == 0 && s->ctm.c == 0)
		{
			float tx0 = s->ctm.a * x0 + s->ctm.e;
			float ty0 = s->ctm.d * y0 + s->ctm.f;
			float tx1 = s->ctm.a * x1 + s->ctm.e;
			float ty1 = s->ctm.d * y1 + s->ctm.f;
			fz_insert_rasterizer_rect(ctx, s->rast, tx1, ty1, tx0, ty0);
			return;
		}
		else if (s->ctm.a == 0 && s->ctm.d == 0)
		{
			float tx0 = s->ctm.c * y0 + s->ctm.e;
			float ty0 = s->ctm.b * x0 + s->ctm.f;
			float tx1 = s->ctm.c * y1 + s->ctm.e;
			float ty1 = s->ctm.b * x1 + s->ctm.f;
			fz_insert_rasterizer_rect(ctx, s->rast, tx1, ty0, tx0, ty1);
			return;
		}
	}

	fz_add_line(ctx, s, x0, y0, x1, y0, 0);
	fz_add_line(ctx, s, x1, y1, x0, y1, 1);
}

static void
fz_add_vert_rect(fz_context *ctx, sctx *s, float x0, float y0, float x1, float y1)
{
	if (fz_antidropout_rasterizer(ctx, s->rast))
	{
		if (s->ctm.b == 0 && s->ctm.c == 0)
		{
			float tx0 = s->ctm.a * x0 + s->ctm.e;
			float ty0 = s->ctm.d * y0 + s->ctm.f;
			float tx1 = s->ctm.a * x1 + s->ctm.e;
			float ty1 = s->ctm.d * y1 + s->ctm.f;
			fz_insert_rasterizer_rect(ctx, s->rast, tx0, ty1, tx1, ty0);
			return;
		}
		else if (s->ctm.a == 0 && s->ctm.d == 0)
		{
			float tx0 = s->ctm.c * y0 + s->ctm.e;
			float ty0 = s->ctm.b * x0 + s->ctm.f;
			float tx1 = s->ctm.c * y1 + s->ctm.e;
			float ty1 = s->ctm.b * x1 + s->ctm.f;
			fz_insert_rasterizer_rect(ctx, s->rast, tx0, ty0, tx1, ty1);
			return;
		}
	}

	fz_add_line(ctx, s, x1, y0, x0, y0, 0);
	fz_add_line(ctx, s, x0, y1, x1, y1, 1);
}

static void
fz_add_arc(fz_context *ctx, sctx *s,
	float xc, float yc,
	float x0, float y0,
	float x1, float y1,
	int rev)
{
	float th0, th1, r;
	float theta;
	float ox, oy, nx, ny;
	int n, i;

	r = fabsf(s->linewidth);
	/* Cove: below this ratio the arc is flatter than a float of size r can
	 * hold, and more segments would only repeat points. */
	theta = 2 * FZ_SQRT2 * sqrtf(fz_max(s->flatness / r, FLT_EPSILON));
	th0 = atan2f(y0, x0);
	th1 = atan2f(y1, x1);

	if (r > 0)
	{
		if (th0 < th1)
			th0 += FZ_PI * 2;
		n = ceilf((th0 - th1) / theta);
	}
	else
	{
		if (th1 < th0)
			th1 += FZ_PI * 2;
		n = ceilf((th1 - th0) / theta);
	}

	if (rev)
	{
		ox = x1;
		oy = y1;
		for (i = n-1; i > 0; i--)
		{
			theta = th0 + (th1 - th0) * i / n;
			nx = cosf(theta) * r;
			ny = sinf(theta) * r;
			fz_add_line(ctx, s, xc + nx, yc + ny, xc + ox, yc + oy, rev);
			ox = nx;
			oy = ny;
		}

		fz_add_line(ctx, s, xc + x0, yc + y0, xc + ox, yc + oy, rev);
	}
	else
	{
		ox = x0;
		oy = y0;
		for (i = 1; i < n; i++)
		{
			theta = th0 + (th1 - th0) * i / n;
			nx = cosf(theta) * r;
			ny = sinf(theta) * r;
			fz_add_line(ctx, s, xc + ox, yc + oy, xc + nx, yc + ny, rev);
			ox = nx;
			oy = ny;
		}

		fz_add_line(ctx, s, xc + ox, yc + oy, xc + x1, yc + y1, rev);
	}
}

/* FLT_TINY * FLT_TINY is approximately FLT_EPSILON */
#define FLT_TINY 3.4e-4F
static int find_normal_vectors(float dx, float dy, float linewidth, float *dlx, float *dly)
{
	if (dx == 0)
	{
		if (dy < FLT_TINY && dy > - FLT_TINY)
			goto tiny;
		else if (dy > 0)
			*dlx = linewidth;
		else
			*dlx = -linewidth;
		*dly = 0;
	}
	else if (dy == 0)
	{
		if (dx < FLT_TINY && dx > - FLT_TINY)
			goto tiny;
		else if (dx > 0)
			*dly = -linewidth;
		else
			*dly = linewidth;
		*dlx = 0;
	}
	else
	{
		float sq = dx * dx + dy * dy;
		float scale;

		if (sq < FLT_EPSILON)
			goto tiny;
		scale = linewidth / sqrtf(sq);
		*dlx = dy * scale;
		*dly = -dx * scale;
	}
	return 0;
tiny:
	*dlx = 0;
	*dly = 0;
	return 1;
}

static void
fz_add_line_join(fz_context *ctx, sctx *s, float ax, float ay, float bx, float by, float cx, float cy, int join_under)
{
	float miterlimit = s->miterlimit;
	float linewidth = s->linewidth;
	fz_linejoin linejoin = s->linejoin;
	float dx0, dy0;
	float dx1, dy1;
	float dlx0, dly0;
	float dlx1, dly1;
	float dmx, dmy;
	float dmr2;
	float scale;
	float cross;
	int rev = 0;

	dx0 = bx - ax;
	dy0 = by - ay;

	dx1 = cx - bx;
	dy1 = cy - by;

	cross = dx1 * dy0 - dx0 * dy1;
	/* Ensure that cross >= 0 */
	if (cross < 0)
	{
		float tmp;
		tmp = dx1; dx1 = -dx0; dx0 = -tmp;
		tmp = dy1; dy1 = -dy0; dy0 = -tmp;
		cross = -cross;
		rev = !rev;
	}

	if (find_normal_vectors(dx0, dy0, linewidth, &dlx0, &dly0))
		linejoin = FZ_LINEJOIN_BEVEL;

	if (find_normal_vectors(dx1, dy1, linewidth, &dlx1, &dly1))
		linejoin = FZ_LINEJOIN_BEVEL;

	dmx = (dlx0 + dlx1) * 0.5f;
	dmy = (dly0 + dly1) * 0.5f;
	dmr2 = dmx * dmx + dmy * dmy;

	if (cross * cross < FLT_EPSILON && dx0 * dx1 + dy0 * dy1 >= 0)
		linejoin = FZ_LINEJOIN_BEVEL;

	/* XPS miter joins are clipped at miterlength, rather than simply
	 * being converted to bevelled joins. */
	if (linejoin == FZ_LINEJOIN_MITER_XPS)
	{
		if (cross == 0)
			linejoin = FZ_LINEJOIN_BEVEL;
		else if (dmr2 * miterlimit * miterlimit >= linewidth * linewidth)
			linejoin = FZ_LINEJOIN_MITER;
	}
	else if (linejoin == FZ_LINEJOIN_MITER)
		if (dmr2 * miterlimit * miterlimit < linewidth * linewidth)
			linejoin = FZ_LINEJOIN_BEVEL;

	if (join_under)
	{
		fz_add_line(ctx, s, bx + dlx1, by + dly1, bx + dlx0, by + dly0, !rev);
	}
	else if (rev)
	{
		fz_add_line(ctx, s, bx + dlx1, by + dly1, bx, by, 0);
		fz_add_line(ctx, s, bx, by, bx + dlx0, by + dly0, 0);
	}
	else
	{
		fz_add_line(ctx, s, bx, by, bx + dlx0, by + dly0, 1);
		fz_add_line(ctx, s, bx + dlx1, by + dly1, bx, by, 1);
	}

	switch (linejoin)
	{
	case FZ_LINEJOIN_MITER_XPS:
	{
		float k, t0x, t0y, t1x, t1y;

		scale = linewidth * linewidth / dmr2;
		dmx *= scale;
		dmy *= scale;
		k = (scale - linewidth * miterlimit / sqrtf(dmr2)) / (scale - 1);
		t0x = bx - dmx + k * (dmx - dlx0);
		t0y = by - dmy + k * (dmy - dly0);
		t1x = bx - dmx + k * (dmx - dlx1);
		t1y = by - dmy + k * (dmy - dly1);

		if (rev)
		{
			fz_add_line(ctx, s, t1x, t1y, bx - dlx1, by - dly1, 1);
			fz_add_line(ctx, s, t0x, t0y, t1x, t1y, 1);
			fz_add_line(ctx, s, bx - dlx0, by - dly0, t0x, t0y, 1);
		}
		else
		{
			fz_add_line(ctx, s, bx - dlx0, by - dly0, t0x, t0y, 0);
			fz_add_line(ctx, s, t0x, t0y, t1x, t1y, 0);
			fz_add_line(ctx, s, t1x, t1y, bx - dlx1, by - dly1, 0);
		}
		break;
	}
	case FZ_LINEJOIN_MITER:
		scale = linewidth * linewidth / dmr2;
		dmx *= scale;
		dmy *= scale;

		if (rev)
		{
			fz_add_line(ctx, s, bx - dmx, by - dmy, bx - dlx1, by - dly1, 1);
			fz_add_line(ctx, s, bx - dlx0, by - dly0, bx - dmx, by - dmy, 1);
		}
		else
		{
			fz_add_line(ctx, s, bx - dlx0, by - dly0, bx - dmx, by - dmy, 0);
			fz_add_line(ctx, s, bx - dmx, by - dmy, bx - dlx1, by - dly1, 0);
		}
		break;

	case FZ_LINEJOIN_BEVEL:
		fz_add_line(ctx, s, bx - dlx0, by - dly0, bx - dlx1, by - dly1, rev);
		break;

	case FZ_LINEJOIN_ROUND:
		fz_add_arc(ctx, s, bx, by, -dlx0, -dly0, -dlx1, -dly1, rev);
		break;

	default:
		assert("Invalid line join" == NULL);
	}
}

static void
do_linecap(fz_context *ctx, sctx *s, float bx, float by, fz_linecap linecap, int rev, float dlx, float dly)
{
	float flatness = s->flatness;
	float linewidth = s->linewidth;

	switch (linecap)
	{
	case FZ_LINECAP_BUTT:
		fz_add_line(ctx, s, bx - dlx, by - dly, bx + dlx, by + dly, rev);
		break;

	case FZ_LINECAP_ROUND:
	{
		int i;
		/* Cove: as in fz_add_arc, so a huge width takes thousands of steps, not billions. */
		int n = ceilf(FZ_PI / (2.0f * FZ_SQRT2 * sqrtf(fz_max(flatness / linewidth, FLT_EPSILON))));
		float ox = bx - dlx;
		float oy = by - dly;
		for (i = 1; i < n; i++)
		{
			float theta = FZ_PI * i / n;
			float cth = cosf(theta);
			float sth = sinf(theta);
			float nx = bx - dlx * cth - dly * sth;
			float ny = by - dly * cth + dlx * sth;
			fz_add_line(ctx, s, ox, oy, nx, ny, rev);
			ox = nx;
			oy = ny;
		}
		fz_add_line(ctx, s, ox, oy, bx + dlx, by + dly, rev);
		break;
	}

	case FZ_LINECAP_SQUARE:
		fz_add_line(ctx, s, bx - dlx, by - dly,
			bx - dlx - dly, by - dly + dlx, rev);
		fz_add_line(ctx, s, bx - dlx - dly, by - dly + dlx,
			bx + dlx - dly, by + dly + dlx, rev);
		fz_add_line(ctx, s, bx + dlx - dly, by + dly + dlx,
			bx + dlx, by + dly, rev);
		break;

	case FZ_LINECAP_TRIANGLE:
	{
		float mx = -dly;
		float my = dlx;
		fz_add_line(ctx, s, bx - dlx, by - dly, bx + mx, by + my, rev);
		fz_add_line(ctx, s, bx + mx, by + my, bx + dlx, by + dly, rev);
		break;
	}

	default:
		assert("Invalid line cap" == NULL);
	}
}

static void
fz_add_line_cap(fz_context *ctx, sctx *s, float ax, float ay, float bx, float by, fz_linecap linecap, int rev)
{
	float linewidth = s->linewidth;
	float dx = bx - ax;
	float dy = by - ay;

	float scale = linewidth / sqrtf(dx * dx + dy * dy);
	float dlx = dy * scale;
	float dly = -dx * scale;

	do_linecap(ctx, s, bx, by, linecap, rev, dlx, dly);
}

static void
fz_add_zero_len_cap(fz_context *ctx, sctx *s, float ax, float ay, fz_linecap linecap, int rev)
{
	float linewidth = s->linewidth;
	float dx = rev ? -s->dirn_x : s->dirn_x;
	float dy = rev ? -s->dirn_y : s->dirn_y;
	float scale, dlx, dly;

	if (dx == 0 && dy == 0)
		return;

	scale = linewidth / sqrtf(dx * dx + dy * dy);
	dlx = dy * scale;
	dly = -dx * scale;

	do_linecap(ctx, s, ax, ay, linecap, rev, dlx, dly);
}

static void
fz_add_line_dot(fz_context *ctx, sctx *s, float ax, float ay)
{
	float flatness = s->flatness;
	float linewidth = s->linewidth;
	int n = ceilf(FZ_PI / (FZ_SQRT2 * sqrtf(fz_max(flatness / linewidth, FLT_EPSILON))));
	float ox = ax - linewidth;
	float oy = ay;
	int i;

	if (n < 3)
		n = 3;
	for (i = 1; i < n; i++)
	{
		float theta = FZ_PI * 2 * i / n;
		float cth = cosf(theta);
		float sth = sinf(theta);
		float nx = ax - cth * linewidth;
		float ny = ay + sth * linewidth;
		fz_add_line(ctx, s, ox, oy, nx, ny, 0);
		ox = nx;
		oy = ny;
	}

	fz_add_line(ctx, s, ox, oy, ax - linewidth, ay, 0);
}

static void
fz_stroke_flush(fz_context *ctx, sctx *s, fz_linecap start_cap, fz_linecap end_cap)
{
	if (s->sn == 1)
	{
		fz_add_line_cap(ctx, s, s->beg[1].x, s->beg[1].y, s->beg[0].x, s->beg[0].y, start_cap, 2);
		fz_add_line_cap(ctx, s, s->seg[0].x, s->seg[0].y, s->seg[1].x, s->seg[1].y, end_cap, 0);
	}
	else if (s->not_just_moves)
	{
		if (s->cap == FZ_LINECAP_ROUND)
		{
			fz_add_line_dot(ctx, s, s->beg[0].x, s->beg[0].y);
		}
		else
		{
			fz_add_zero_len_cap(ctx, s, s->beg[0].x, s->beg[0].y, s->cap, 2);
			fz_add_zero_len_cap(ctx, s, s->beg[0].x, s->beg[0].y, s->cap, 0);
		}
	}

	fz_gap_rasterizer(ctx, s->rast);
}

static void
fz_stroke_moveto(fz_context *ctx, void *s_, float x, float y)
{
	struct sctx *s = (struct sctx *)s_;

	s->seg[0].x = s->beg[0].x = x;
	s->seg[0].y = s->beg[0].y = y;
	s->sn = 0;
	s->not_just_moves = 0;
	s->from_bezier = 0;
	s->dirn_x = 0;
	s->dirn_y = 0;
}

/* Cove: -1 for a point so far above what is being drawn that nothing around it
 * reaches that, 1 for one as far below, and 0 for any other. In a page with
 * many lines most of them are beside the strip or tile. */
static int
beside(const sctx *s, float x, float y)
{
	float bx = s->ctm.b * x, dy = s->ctm.d * y;
	float ty = bx + dy + s->ctm.f;
	float rounding = (fabsf(bx) + fabsf(dy) + fabsf(s->ctm.f)) * 1e-6f;
	return ty + rounding < s->top ? -1 : ty - rounding > s->bottom;
}

static void
fz_stroke_lineto_aux(fz_context *ctx, sctx *s, float x, float y, int from_bezier, float dirn_x, float dirn_y)
{
	float ox = s->seg[s->sn].x;
	float oy = s->seg[s->sn].y;
	float dx = x - ox;
	float dy = y - oy;
	float dlx, dly;
	int side;

	s->not_just_moves = 1;

	/* We store the direction (as used for the alignment of caps etc) based on the
	 * direction we are passed in. */
	s->dirn_x = dirn_x;
	s->dirn_y = dirn_y;

	/* We calculate the normal vectors from the delta that we have just moved. */
	if (find_normal_vectors(dx, dy, s->linewidth, &dlx, &dly))
	{
		return;
	}

	side = beside(s, ox, oy);
	if (s->sn == 1 && side == 0)
		fz_add_line_join(ctx, s, s->seg[0].x, s->seg[0].y, ox, oy, x, y, s->from_bezier & from_bezier);

#if 1
	if (side != 0 && side == beside(s, x, y))
	{
		/* nothing to draw */
	}
	else if (0 && dx == 0)
	{
		fz_add_vert_rect(ctx, s, ox - dlx, oy, x + dlx, y);
	}
	else if (dy == 0)
	{
		fz_add_horiz_rect(ctx, s, ox, oy - dly, x, y + dly);
	}
	else
#endif
	{

		fz_add_line(ctx, s, ox - dlx, oy - dly, x - dlx, y - dly, 0);
		fz_add_line(ctx, s, x + dlx, y + dly, ox + dlx, oy + dly, 1);
	}

	if (s->sn)
	{
		s->seg[0] = s->seg[1];
		s->seg[1].x = x;
		s->seg[1].y = y;
	}
	else
	{
		s->seg[1].x = s->beg[1].x = x;
		s->seg[1].y = s->beg[1].y = y;
		s->sn = 1;
	}
	s->from_bezier = from_bezier;
}

static void
fz_stroke_lineto(fz_context *ctx, sctx *s, float x, float y, int from_bezier)
{
	float ox = s->seg[s->sn].x;
	float oy = s->seg[s->sn].y;
	float dx = x - ox;
	float dy = y - oy;
	fz_stroke_lineto_aux(ctx, s, x, y, from_bezier, dx, dy);
}

static void
fz_stroke_closepath(fz_context *ctx, sctx *s)
{
	if (s->sn == 1)
	{
		fz_stroke_lineto(ctx, s, s->beg[0].x, s->beg[0].y, 0);
		/* fz_stroke_lineto will *normally* end up with s->seg[1] being the x,y coords passed in.
		 * As such, the following line should draw a linejoin between the closing segment of this
		 * subpath (seg[0]->seg[1]) == (seg[0]->beg[0]) and the first segment of this subpath
		 * (beg[0]->beg[1]).
		 * In cases where the line was already at an x,y infinitesimally close to s->beg[0],
		 * fz_stroke_lineto may exit without doing any processing. This leaves seg[0]->seg[1]
		 * pointing at the penultimate line segment. Thus this draws a linejoin between that
		 * penultimate segment and the end segment. This is what we want. */
		if (beside(s, s->beg[0].x, s->beg[0].y) == 0)
			fz_add_line_join(ctx, s, s->seg[0].x, s->seg[0].y, s->beg[0].x, s->beg[0].y, s->beg[1].x, s->beg[1].y, 0);
	}
	else if (s->cap == FZ_LINECAP_ROUND)
	{
		fz_add_line_dot(ctx, s, s->beg[0].x, s->beg[0].y);
	}

	s->seg[0] = s->beg[0];
	s->sn = 0;
	s->not_just_moves = 0;
	s->from_bezier = 0;
	s->dirn_x = 0;
	s->dirn_y = 0;

	fz_gap_rasterizer(ctx, s->rast);
}

static void
fz_stroke_bezier(fz_context *ctx, struct sctx *s,
	float xa, float ya,
	float xb, float yb,
	float xc, float yc,
	float xd, float yd, int depth)
{
	float dmax;
	float xab, yab;
	float xbc, ybc;
	float xcd, ycd;
	float xabc, yabc;
	float xbcd, ybcd;
	float xabcd, yabcd;

	/* termination check */
	dmax = fz_abs(xa - xb);
	dmax = fz_max(dmax, fz_abs(ya - yb));
	dmax = fz_max(dmax, fz_abs(xd - xc));
	dmax = fz_max(dmax, fz_abs(yd - yc));
	if (dmax < s->flatness || depth >= MAX_DEPTH)
	{
		fz_stroke_lineto(ctx, s, xd, yd, 1);
		return;
	}

	xab = xa + xb;
	yab = ya + yb;
	xbc = xb + xc;
	ybc = yb + yc;
	xcd = xc + xd;
	ycd = yc + yd;

	xabc = xab + xbc;
	yabc = yab + ybc;
	xbcd = xbc + xcd;
	ybcd = ybc + ycd;

	xabcd = xabc + xbcd;
	yabcd = yabc + ybcd;

	xab *= 0.5f; yab *= 0.5f;
	/* xbc *= 0.5f; ybc *= 0.5f; */
	xcd *= 0.5f; ycd *= 0.5f;

	xabc *= 0.25f; yabc *= 0.25f;
	xbcd *= 0.25f; ybcd *= 0.25f;

	xabcd *= 0.125f; yabcd *= 0.125f;

	fz_stroke_bezier(ctx, s, xa, ya, xab, yab, xabc, yabc, xabcd, yabcd, depth + 1);
	fz_stroke_bezier(ctx, s, xabcd, yabcd, xbcd, ybcd, xcd, ycd, xd, yd, depth + 1);
}

static void
fz_stroke_quad(fz_context *ctx, struct sctx *s,
	float xa, float ya,
	float xb, float yb,
	float xc, float yc, int depth)
{
	float dmax;
	float xab, yab;
	float xbc, ybc;
	float xabc, yabc;

	/* termination check */
	dmax = fz_abs(xa - xb);
	dmax = fz_max(dmax, fz_abs(ya - yb));
	dmax = fz_max(dmax, fz_abs(xc - xb));
	dmax = fz_max(dmax, fz_abs(yc - yb));
	if (dmax < s->flatness || depth >= MAX_DEPTH)
	{
		fz_stroke_lineto(ctx, s, xc, yc, 1);
		return;
	}

	xab = xa + xb;
	yab = ya + yb;
	xbc = xb + xc;
	ybc = yb + yc;

	xabc = xab + xbc;
	yabc = yab + ybc;

	xab *= 0.5f; yab *= 0.5f;
	xbc *= 0.5f; ybc *= 0.5f;

	xabc *= 0.25f; yabc *= 0.25f;

	fz_stroke_quad(ctx, s, xa, ya, xab, yab, xabc, yabc, depth + 1);
	fz_stroke_quad(ctx, s, xabc, yabc, xbc, ybc, xc, yc, depth + 1);
}

static void
stroke_moveto(fz_context *ctx, void *s_, float x, float y)
{
	sctx *s = (sctx *)s_;

	fz_stroke_flush(ctx, s, s->stroke->start_cap, s->stroke->end_cap);
	fz_stroke_moveto(ctx, s, x, y);
	s->cur.x = x;
	s->cur.y = y;
}

static void
stroke_lineto(fz_context *ctx, void *s_, float x, float y)
{
	sctx *s = (sctx *)s_;

	fz_stroke_lineto(ctx, s, x, y, 0);
	s->cur.x = x;
	s->cur.y = y;
}

static void
stroke_curveto(fz_context *ctx, void *s_, float x1, float y1, float x2, float y2, float x3, float y3)
{
	sctx *s = (sctx *)s_;

	fz_stroke_bezier(ctx, s, s->cur.x, s->cur.y, x1, y1, x2, y2, x3, y3, 0);
	s->cur.x = x3;
	s->cur.y = y3;
}

static void
stroke_quadto(fz_context *ctx, void *s_, float x1, float y1, float x2, float y2)
{
	sctx *s = (sctx *)s_;

	fz_stroke_quad(ctx, s, s->cur.x, s->cur.y, x1, y1, x2, y2, 0);
	s->cur.x = x2;
	s->cur.y = y2;
}

static void
stroke_close(fz_context *ctx, void *s_)
{
	sctx *s = (sctx *)s_;

	fz_stroke_closepath(ctx, s);
}

static const fz_path_walker stroke_proc =
{
	stroke_moveto,
	stroke_lineto,
	stroke_curveto,
	stroke_close,
	stroke_quadto
};

static void
fz_dash_moveto(fz_context *ctx, struct sctx *s, float x, float y)
{
	s->toggle = 1;
	s->offset = 0;
	s->phase = s->dash_phase;

	while (s->phase > 0 && s->phase >= s->dash_list[s->offset])
	{
		s->toggle = !s->toggle;
		s->phase -= s->dash_list[s->offset];
		s->offset ++;
		if (s->offset == s->dash_len)
			s->offset = 0;
	}

	s->dash_cur.x = x;
	s->dash_cur.y = y;

	if (s->toggle)
	{
		fz_stroke_flush(ctx, s, s->cap, s->stroke->end_cap);
		s->cap = s->stroke->start_cap;
		fz_stroke_moveto(ctx, s, x, y);
	}
}

/* The part of a line that is on screen, from *in to *out as shares of its
 * length. Of a hidden line that is only its end. */
static void
visible_part(fz_rect rect, float ax, float ay, double dx, double dy, double *in, double *out)
{
	double start[2] = { ax, ay }, d[2] = { dx, dy };
	double low[2] = { rect.x0, rect.y0 }, high[2] = { rect.x1, rect.y1 };
	int i;

	*in = 0;
	*out = 1;
	for (i = 0; i < 2; i++)
	{
		if (d[i] != 0)
		{
			double t0 = (low[i] - start[i]) / d[i];
			double t1 = (high[i] - start[i]) / d[i];
			*in = fmax(*in, fmin(t0, t1));
			*out = fmin(*out, fmax(t0, t1));
		}
		else if (start[i] < low[i] || start[i] > high[i])
			*out = -1;
	}
	if (*in > *out)
		*in = *out = 1;
}

/* Cove: every dash is placed by its distance from the start of the line, not
 * from the dash before it. Then those off screen can be left out, a whole
 * pattern at a time, without moving the others. */
/* Always moves on: beyond 2^53, adding one to a number leaves it as it is. */
static double
skip_patterns(double patterns, double count)
{
	return fmax(patterns + count, nextafter(patterns, INFINITY));
}

/* Cove: the way from a to b, also where it is longer than a float can say. */
static double
way(float a, float b)
{
	float d = b - a;
	return isfinite(d) ? d : (double)b - a;
}

static void
fz_dash_lineto(fz_context *ctx, struct sctx *s, float bx, float by, int from_bezier)
{
	float ax = s->dash_cur.x;
	float ay = s->dash_cur.y;
	double dx = way(ax, bx);
	double dy = way(ay, by);
	float dirn_x = fz_clampd(dx, -FLT_MAX, FLT_MAX);
	float dirn_y = fz_clampd(dy, -FLT_MAX, FLT_MAX);
	double total = hypot(dx, dy);
	double first = s->dash_list[s->offset] - s->phase;
	double last = -s->phase;
	double patterns = 0, part = 0;
	double in, out;
	int done = 0;
	int dash_cap = s->stroke->dash_cap;

	/* Cove: a line without an end has no place for a dash. */
	if (!isfinite(total))
	{
		s->dash_cur.x = bx;
		s->dash_cur.y = by;
		return;
	}

	visible_part(s->rect, ax, ay, dx, dy, &in, &out);
	in *= total;
	out *= total;

	while (1)
	{
		/* Where the dash or gap we are in ends. */
		double next = first + patterns * s->dash_period + part;
		if (!(total > next))
			break;
		if (!s->toggle)
		{
			double target = next < in ? in : next > out ? total : next;
			double skip = floor((target - next) / s->dash_period) - 1;
			if (skip >= 1)
			{
				patterns = skip_patterns(patterns, skip);
				continue;
			}
		}

		if (s->toggle)
		{
			fz_stroke_lineto_aux(ctx, s, ax + next / total * dx, ay + next / total * dy, from_bezier, dirn_x, dirn_y);
		}
		else
		{
			fz_stroke_flush(ctx, s, s->cap, dash_cap);
			s->cap = dash_cap;
			fz_stroke_moveto(ctx, s, ax + next / total * dx, ay + next / total * dy);
		}

		last = next;
		s->toggle = !s->toggle;
		s->offset++;
		if (s->offset == s->dash_len)
			s->offset = 0;
		part += s->dash_list[s->offset];
		done++;
		if (done == s->dash_turn)
		{
			done = 0;
			part = 0;
			patterns = skip_patterns(patterns, 1);
		}
	}

	s->phase = total - last;
	s->dash_cur.x = bx;
	s->dash_cur.y = by;
	if (s->toggle)
		fz_stroke_lineto_aux(ctx, s, bx, by, from_bezier, dirn_x, dirn_y);
}

static void
fz_dash_bezier(fz_context *ctx, struct sctx *s,
	float xa, float ya,
	float xb, float yb,
	float xc, float yc,
	float xd, float yd, int depth)
{
	float dmax;
	float xab, yab;
	float xbc, ybc;
	float xcd, ycd;
	float xabc, yabc;
	float xbcd, ybcd;
	float xabcd, yabcd;

	/* termination check */
	dmax = fz_abs(xa - xb);
	dmax = fz_max(dmax, fz_abs(ya - yb));
	dmax = fz_max(dmax, fz_abs(xd - xc));
	dmax = fz_max(dmax, fz_abs(yd - yc));
	if (dmax < s->flatness || depth >= MAX_DEPTH)
	{
		fz_dash_lineto(ctx, s, xd, yd, 1);
		return;
	}

	xab = xa + xb;
	yab = ya + yb;
	xbc = xb + xc;
	ybc = yb + yc;
	xcd = xc + xd;
	ycd = yc + yd;

	xabc = xab + xbc;
	yabc = yab + ybc;
	xbcd = xbc + xcd;
	ybcd = ybc + ycd;

	xabcd = xabc + xbcd;
	yabcd = yabc + ybcd;

	xab *= 0.5f; yab *= 0.5f;
	/* xbc *= 0.5f; ybc *= 0.5f; */
	xcd *= 0.5f; ycd *= 0.5f;

	xabc *= 0.25f; yabc *= 0.25f;
	xbcd *= 0.25f; ybcd *= 0.25f;

	xabcd *= 0.125f; yabcd *= 0.125f;

	fz_dash_bezier(ctx, s, xa, ya, xab, yab, xabc, yabc, xabcd, yabcd, depth + 1);
	fz_dash_bezier(ctx, s, xabcd, yabcd, xbcd, ybcd, xcd, ycd, xd, yd, depth + 1);
}

static void
fz_dash_quad(fz_context *ctx, struct sctx *s,
	float xa, float ya,
	float xb, float yb,
	float xc, float yc, int depth)
{
	float dmax;
	float xab, yab;
	float xbc, ybc;
	float xabc, yabc;

	/* termination check */
	dmax = fz_abs(xa - xb);
	dmax = fz_max(dmax, fz_abs(ya - yb));
	dmax = fz_max(dmax, fz_abs(xc - xb));
	dmax = fz_max(dmax, fz_abs(yc - yb));
	if (dmax < s->flatness || depth >= MAX_DEPTH)
	{
		fz_dash_lineto(ctx, s, xc, yc, 1);
		return;
	}

	xab = xa + xb;
	yab = ya + yb;
	xbc = xb + xc;
	ybc = yb + yc;

	xabc = xab + xbc;
	yabc = yab + ybc;

	xab *= 0.5f; yab *= 0.5f;
	xbc *= 0.5f; ybc *= 0.5f;

	xabc *= 0.25f; yabc *= 0.25f;

	fz_dash_quad(ctx, s, xa, ya, xab, yab, xabc, yabc, depth + 1);
	fz_dash_quad(ctx, s, xabc, yabc, xbc, ybc, xc, yc, depth + 1);
}

static void
dash_moveto(fz_context *ctx, void *s_, float x, float y)
{
	sctx *s = (sctx *)s_;

	fz_dash_moveto(ctx, s, x, y);
	s->dash_beg.x = s->cur.x = x;
	s->dash_beg.y = s->cur.y = y;
}

static void
dash_lineto(fz_context *ctx, void *s_, float x, float y)
{
	sctx *s = (sctx *)s_;

	fz_dash_lineto(ctx, s, x, y, 0);
	s->cur.x = x;
	s->cur.y = y;
}

static void
dash_curveto(fz_context *ctx, void *s_, float x1, float y1, float x2, float y2, float x3, float y3)
{
	sctx *s = (sctx *)s_;

	fz_dash_bezier(ctx, s, s->cur.x, s->cur.y, x1, y1, x2, y2, x3, y3, 0);
	s->cur.x = x3;
	s->cur.y = y3;
}

static void
dash_quadto(fz_context *ctx, void *s_, float x1, float y1, float x2, float y2)
{
	sctx *s = (sctx *)s_;

	fz_dash_quad(ctx, s, s->cur.x, s->cur.y, x1, y1, x2, y2, 0);
	s->cur.x = x2;
	s->cur.y = y2;
}

static void
dash_close(fz_context *ctx, void *s_)
{
	sctx *s = (sctx *)s_;

	fz_dash_lineto(ctx, s, s->dash_beg.x, s->dash_beg.y, 0);
	s->cur.x = s->dash_beg.x;
	s->cur.y = s->dash_beg.y;
}

static const fz_path_walker dash_proc =
{
	dash_moveto,
	dash_lineto,
	dash_curveto,
	dash_close,
	dash_quadto
};

/* Cove: dashes far smaller than a pixel show as a paler line. */
#define FINE_DASHES 0.125f	/* a whole pattern below this many pixels is not drawn dash by dash */
#define MANY_PATTERNS 1000000.0	/* unless a short line needs it, and up to this many */

typedef struct
{
	fz_point start, cur;
	int open;
	double length, shortest, total;
} path_lengths;

static void
measure_end(path_lengths *m)
{
	if (m->open)
	{
		m->shortest = m->length < m->shortest ? m->length : m->shortest;
		m->total += m->length;
	}
	m->open = 0;
	m->length = 0;
}

static void
measure_moveto(fz_context *ctx, void *m_, float x, float y)
{
	path_lengths *m = m_;
	measure_end(m);
	m->start = m->cur = fz_make_point(x, y);
}

static void
measure_lineto(fz_context *ctx, void *m_, float x, float y)
{
	path_lengths *m = m_;
	m->length += hypot((double)x - m->cur.x, (double)y - m->cur.y);
	m->cur = fz_make_point(x, y);
	m->open = 1;
}

static void
measure_curveto(fz_context *ctx, void *m, float x1, float y1, float x2, float y2, float x3, float y3)
{
	measure_lineto(ctx, m, x1, y1);
	measure_lineto(ctx, m, x2, y2);
	measure_lineto(ctx, m, x3, y3);
}

static void
measure_closepath(fz_context *ctx, void *m_)
{
	path_lengths *m = m_;
	measure_lineto(ctx, m, m->start.x, m->start.y);
	measure_end(m);
}

static const fz_path_walker measure_proc =
{
	measure_moveto,
	measure_lineto,
	measure_curveto,
	measure_closepath
};

/* The part of a gap that the caps on both sides leave open, as an average over
 * the width of the line. */
static double
open_gap(double gap, double width, fz_linecap cap)
{
	double r = width / 2, y;

	if (cap == FZ_LINECAP_SQUARE)
		return gap > width ? gap - width : 0;
	if (cap != FZ_LINECAP_ROUND || r <= 0)
		return gap;
	if (gap >= width)
		return gap - FZ_PI * r / 2;
	/* The round ends meet in the middle; it stays open beyond y. */
	y = sqrt(r * r - gap * gap / 4);
	return (gap * (r - y) - (r * r * acos(y / r) - y * gap / 2)) / r;
}

float
fz_fine_dash_coverage(fz_context *ctx, const fz_path *path, const fz_stroke_state *stroke, fz_matrix ctm)
{
	path_lengths m = { { 0 } };
	double period = 0, gaps = 0;
	int i, len = stroke->dash_len;
	/* Of an odd number, every one is a dash and a gap in turn. */
	int turns = len & 1 ? 2 * len : len;

	if (len <= 0)
		return 1;
	for (i = 0; i < turns; i++)
	{
		double d = stroke->dash_list[i % len];
		if (!(d >= 0))
			return 1;
		period += d;
		if (i & 1)
			gaps += open_gap(d, stroke->linewidth, stroke->dash_cap);
	}
	if (!(period > 0) || period * fz_matrix_max_expansion(ctm) >= FINE_DASHES * (len & 1 ? 2 : 1))
		return 1;

	m.shortest = period * 10;
	fz_walk_path(ctx, path, &measure_proc, &m);
	measure_end(&m);
	if (m.shortest < period * 10 && m.total < period * MANY_PATTERNS)
		return 1;

	return fz_clamp(1 - gaps / period, 0, 1);
}

static int
do_flatten_stroke(fz_context *ctx, fz_rasterizer *rast, const fz_path *path, const fz_stroke_state *stroke, fz_matrix ctm, float flatness, float linewidth, int solid)
{
	struct sctx s;
	const fz_path_walker *proc = &stroke_proc;
	fz_rect drawn = fz_scissor_rasterizer(ctx, rast);
	/* As far as a pointed corner goes, and a pixel. */
	float reach = linewidth * 0.5f * (fz_max(stroke->miterlimit, 1) + 1) * (fabsf(ctm.b) + fabsf(ctm.d)) + 1;

	s.stroke = stroke;
	s.rast = rast;
	s.ctm = ctm;
	s.flatness = flatness;
	s.linejoin = stroke->linejoin;
	s.linewidth = linewidth * 0.5f; /* hairlines use a different value from the path value */
	s.miterlimit = stroke->miterlimit;
	s.sn = 0;
	s.not_just_moves = 0;
	s.toggle = 0;
	s.offset = 0;
	s.phase = 0;
	s.dirn_x = 0;
	s.dirn_y = 0;

	s.top = drawn.y0 - reach;
	s.bottom = drawn.y1 + reach;

	s.cap = stroke->start_cap;

	s.dash_list = NULL;
	s.dash_len = stroke->dash_len;
	if (s.dash_len > 0)
	{
		int i;
		fz_matrix inv;
		const float *list = stroke->dash_list;

		/* An odd number swaps dashes and gaps every time round. */
		s.dash_turn = s.dash_len & 1 ? s.dash_len * 2 : s.dash_len;
		s.dash_period = 0;
		for (i = 0; i < s.dash_turn; i++)
			s.dash_period += list[i % s.dash_len];
		if (s.dash_period == 0)
			return 1;

		s.rect = drawn;
		if (fz_try_invert_matrix(&inv, ctm))
			return 1;
		s.rect = fz_transform_rect(s.rect, inv);
		s.rect.x0 -= linewidth;
		s.rect.x1 += linewidth;
		s.rect.y0 -= linewidth;
		s.rect.y1 += linewidth;

		/* Cove: nobody can tell this many dashes from a solid line. A line as wide as a
		 * number can be, or a flattened page, would have billions. */
		if (s.dash_period > 0 && !solid &&
			fz_max(s.rect.x1 - s.rect.x0, s.rect.y1 - s.rect.y0) <= 100000 * s.dash_period)
		{
			proc = &dash_proc;
			s.dash_phase = fmod(stroke->dash_phase, s.dash_period);
			if (s.dash_phase < 0)
				s.dash_phase += s.dash_period;
			s.dash_list = list;
		}
	}

	s.cur.x = s.cur.y = 0;
	fz_walk_path(ctx, path, proc, &s);
	fz_stroke_flush(ctx, &s, s.cap, stroke->end_cap);

	return fz_is_empty_irect(fz_bound_rasterizer(ctx, rast));
}

int
fz_flatten_stroke_path(fz_context *ctx, fz_rasterizer *rast, const fz_path *path, const fz_stroke_state *stroke, fz_matrix ctm, float flatness, float linewidth, float coverage, fz_irect scissor, fz_irect *bbox)
{
	int empty;
	int solid = coverage < 1;
	fz_irect local_bbox;
	if (!bbox)
		bbox = &local_bbox;

	if (fz_reset_rasterizer(ctx, rast, scissor))
	{
		empty = do_flatten_stroke(ctx, rast, path, stroke, ctm, flatness, linewidth, solid);
		if (empty)
			return *bbox = fz_empty_irect, 1;
		fz_postindex_rasterizer(ctx, rast);
	}

	empty = do_flatten_stroke(ctx, rast, path, stroke, ctm, flatness, linewidth, solid);
	if (empty)
		return *bbox = fz_empty_irect, 1;

	*bbox = fz_intersect_irect(scissor, fz_bound_rasterizer(ctx, rast));
	return fz_is_empty_irect(*bbox);
}
