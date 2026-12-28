/* Cove: forms inside forms and patterns inside patterns, taken down once each
 * for the kernels that draw them together, see mupdf/fitz/cove.h.
 *
 * Whatever a scene cannot hold (text, pictures, other color spaces) ends the
 * recording with FZ_ERROR_ABORT, and MuPDF draws the form as it always does. */

#include "mupdf/fitz.h"
#include "mupdf/pdf.h"

#include "pdf-cove.h"

#include <math.h>
#include <string.h>

typedef struct
{
	pdf_processor super;
	pdf_document *doc;
	fz_default_colorspaces *default_cs;
	const fz_cove_kernels *kernels;
	fz_cove_scene *scene;
	fz_cookie cookie;
	fz_shade **shades; /* their numbers are their places here */
	int shades_len, shades_cap;
} scene_processor;

static void
unfit(fz_context *ctx)
{
	fz_throw(ctx, FZ_ERROR_ABORT, "not for a scene");
}

static int
step(fz_context *ctx, pdf_processor *proc, fz_cove_step what, const double *v, int n)
{
	scene_processor *p = (scene_processor *)proc;
	int result = p->kernels->scene_step(p->scene, what, v, n);
	if (result == FZ_COVE_UNFIT)
		unfit(ctx);
	return result;
}

#define STEP(what, ...) do { \
	const double v_[] = { __VA_ARGS__ }; \
	step(ctx, proc, what, v_, nelem(v_)); \
} while (0)

/* Graphics state */

static void s_w(fz_context *ctx, pdf_processor *proc, float w) { STEP(FZ_COVE_WIDTH, w); }
static void s_j(fz_context *ctx, pdf_processor *proc, int j) { STEP(FZ_COVE_JOIN, j); }
static void s_J(fz_context *ctx, pdf_processor *proc, int J) { STEP(FZ_COVE_CAP, J); }
static void s_M(fz_context *ctx, pdf_processor *proc, float M) { STEP(FZ_COVE_MITER, M); }

static void
s_d(fz_context *ctx, pdf_processor *proc, pdf_obj *array, float phase)
{
	double v[33];
	int i, n = pdf_array_len(ctx, array);
	if (n >= (int)nelem(v))
		unfit(ctx);
	v[0] = phase;
	for (i = 0; i < n; i++)
		v[i + 1] = pdf_array_get_real(ctx, array, i);
	step(ctx, proc, FZ_COVE_DASH, v, n + 1);
}

static void
s_gs_BM(fz_context *ctx, pdf_processor *proc, const char *name)
{
	STEP(FZ_COVE_BLEND, fz_lookup_blendmode(name));
}

static void s_gs_ca(fz_context *ctx, pdf_processor *proc, float alpha) { STEP(FZ_COVE_FILL_ALPHA, alpha); }
static void s_gs_CA(fz_context *ctx, pdf_processor *proc, float alpha) { STEP(FZ_COVE_STROKE_ALPHA, alpha); }
static void s_gs_OP(fz_context *ctx, pdf_processor *proc, int on) { if (on) unfit(ctx); }

static void s_q(fz_context *ctx, pdf_processor *proc) { step(ctx, proc, FZ_COVE_SAVE, NULL, 0); }
static void s_Q(fz_context *ctx, pdf_processor *proc) { step(ctx, proc, FZ_COVE_RESTORE, NULL, 0); }

static void
s_cm(fz_context *ctx, pdf_processor *proc, float a, float b, float c, float d, float e, float f)
{
	STEP(FZ_COVE_CONCAT, a, b, c, d, e, f);
}

/* Paths */

static void s_m(fz_context *ctx, pdf_processor *proc, float x, float y) { STEP(FZ_COVE_MOVE, x, y); }
static void s_l(fz_context *ctx, pdf_processor *proc, float x, float y) { STEP(FZ_COVE_LINE, x, y); }
static void s_h(fz_context *ctx, pdf_processor *proc) { step(ctx, proc, FZ_COVE_CLOSE, NULL, 0); }

static void
s_c(fz_context *ctx, pdf_processor *proc, float x1, float y1, float x2, float y2, float x3, float y3)
{
	STEP(FZ_COVE_CURVE, x1, y1, x2, y2, x3, y3);
}

static void
s_v(fz_context *ctx, pdf_processor *proc, float x2, float y2, float x3, float y3)
{
	/* Four numbers: the first control point is where the path is. */
	STEP(FZ_COVE_CURVE, x2, y2, x3, y3);
}

static void
s_y(fz_context *ctx, pdf_processor *proc, float x1, float y1, float x3, float y3)
{
	STEP(FZ_COVE_CURVE, x1, y1, x3, y3, x3, y3);
}

static void
s_re(fz_context *ctx, pdf_processor *proc, float x, float y, float w, float h)
{
	STEP(FZ_COVE_MOVE, x, y);
	STEP(FZ_COVE_LINE, (double)x + w, y);
	STEP(FZ_COVE_LINE, (double)x + w, (double)y + h);
	STEP(FZ_COVE_LINE, x, (double)y + h);
	s_h(ctx, proc);
}

/* fill (1 non-zero, 2 even-odd), stroke */
static void s_S(fz_context *ctx, pdf_processor *proc) { STEP(FZ_COVE_PAINT, 0, 1); }
static void s_s(fz_context *ctx, pdf_processor *proc) { s_h(ctx, proc); STEP(FZ_COVE_PAINT, 0, 1); }
static void s_f(fz_context *ctx, pdf_processor *proc) { STEP(FZ_COVE_PAINT, 1, 0); }
static void s_fstar(fz_context *ctx, pdf_processor *proc) { STEP(FZ_COVE_PAINT, 2, 0); }
static void s_B(fz_context *ctx, pdf_processor *proc) { STEP(FZ_COVE_PAINT, 1, 1); }
static void s_Bstar(fz_context *ctx, pdf_processor *proc) { STEP(FZ_COVE_PAINT, 2, 1); }
static void s_b(fz_context *ctx, pdf_processor *proc) { s_h(ctx, proc); STEP(FZ_COVE_PAINT, 1, 1); }
static void s_bstar(fz_context *ctx, pdf_processor *proc) { s_h(ctx, proc); STEP(FZ_COVE_PAINT, 2, 1); }
static void s_n(fz_context *ctx, pdf_processor *proc) { STEP(FZ_COVE_PAINT, 0, 0); }
static void s_W(fz_context *ctx, pdf_processor *proc) { STEP(FZ_COVE_CLIP, 1); }
static void s_Wstar(fz_context *ctx, pdf_processor *proc) { STEP(FZ_COVE_CLIP, 2); }

/* Colors */

static void s_RG(fz_context *ctx, pdf_processor *proc, float r, float g, float b) { STEP(FZ_COVE_STROKE_COLOR, r, g, b); }
static void s_rg(fz_context *ctx, pdf_processor *proc, float r, float g, float b) { STEP(FZ_COVE_FILL_COLOR, r, g, b); }
static void s_G(fz_context *ctx, pdf_processor *proc, float g) { s_RG(ctx, proc, g, g, g); }
static void s_g(fz_context *ctx, pdf_processor *proc, float g) { s_rg(ctx, proc, g, g, g); }

static void
check_colorspace(fz_context *ctx, pdf_processor *proc, fz_colorspace *cs)
{
	/* None is a pattern's. */
	if (cs && !pdf_cove_is_plain(ctx, ((scene_processor *)proc)->default_cs, cs))
		unfit(ctx);
}

static void
s_CS(fz_context *ctx, pdf_processor *proc, const char *name, fz_colorspace *cs)
{
	check_colorspace(ctx, proc, cs);
	s_RG(ctx, proc, 0, 0, 0);
}

static void
s_cs(fz_context *ctx, pdf_processor *proc, const char *name, fz_colorspace *cs)
{
	check_colorspace(ctx, proc, cs);
	s_rg(ctx, proc, 0, 0, 0);
}

static void
set_color(fz_context *ctx, pdf_processor *proc, fz_cove_step what, int n, const float *c)
{
	if (n != 1 && n != 3)
		unfit(ctx);
	STEP(what, c[0], c[n == 1 ? 0 : 1], c[n == 1 ? 0 : 2]);
}

static void s_SC(fz_context *ctx, pdf_processor *proc, int n, float *c) { set_color(ctx, proc, FZ_COVE_STROKE_COLOR, n, c); }
static void s_sc(fz_context *ctx, pdf_processor *proc, int n, float *c) { set_color(ctx, proc, FZ_COVE_FILL_COLOR, n, c); }

static int record_pattern(fz_context *ctx, pdf_processor *proc, pdf_pattern *pat);

static void
set_pattern(fz_context *ctx, pdf_processor *proc, fz_cove_step what, pdf_pattern *pat, int n, const float *c)
{
	double v[4] = { 0 };
	int i;
	v[0] = record_pattern(ctx, proc, pat);
	if (pat->ismask)
	{
		if (n != 1 && n != 3)
			unfit(ctx);
		for (i = 0; i < 3; i++)
			v[1 + i] = c[n == 1 ? 0 : i];
	}
	step(ctx, proc, what, v, 4);
}

static void
s_SC_pattern(fz_context *ctx, pdf_processor *proc, const char *name, pdf_pattern *pat, int n, float *c)
{
	set_pattern(ctx, proc, FZ_COVE_STROKE_PATTERN, pat, n, c);
}

static void
s_sc_pattern(fz_context *ctx, pdf_processor *proc, const char *name, pdf_pattern *pat, int n, float *c)
{
	set_pattern(ctx, proc, FZ_COVE_FILL_PATTERN, pat, n, c);
}

int
pdf_cove_read_gradient(fz_context *ctx, fz_default_colorspaces *default_cs, fz_shade *shade, fz_cove_shading *to)
{
	int i, k;

	if ((shade->type != FZ_LINEAR && shade->type != FZ_RADIAL) || shade->function_stride <= 0)
		return 0;
	if (shade->use_background || !fz_is_infinite_rect(shade->bbox) || !pdf_cove_is_plain(ctx, default_cs, shade->colorspace))
		return 0;
	memset(to, 0, sizeof *to);
	to->type = shade->type;
	to->samples = shade->function;
	to->stride = shade->function_stride;
	to->outputs = fz_colorspace_n(ctx, shade->colorspace);
	for (i = 0; i < 2; i++)
	{
		for (k = 0; k < 3; k++)
			to->numbers[3 * i + k] = shade->u.l_or_r.coords[i][k];
		to->extend[i] = shade->u.l_or_r.extend[i];
	}
	return 1;
}

/* The number of a shading, which is new to the scene if it is the last one. */
static int
record_shade(fz_context *ctx, pdf_processor *proc, fz_shade *shade)
{
	scene_processor *p = (scene_processor *)proc;
	fz_cove_shading s = { 0 };
	int i;

	for (i = 0; i < p->shades_len; i++)
		if (p->shades[i] == shade)
			return i;
	if (p->shades_len == p->shades_cap)
	{
		int cap = p->shades_cap ? 2 * p->shades_cap : 16;
		p->shades = fz_realloc_array(ctx, p->shades, cap, fz_shade *);
		p->shades_cap = cap;
	}

	if (shade->type == FZ_FUNCTION_BASED && shade->program)
	{
		fz_matrix m = shade->u.f.matrix;
		if (!fz_is_infinite_rect(shade->bbox) || !pdf_cove_is_plain(ctx, p->default_cs, shade->colorspace))
			unfit(ctx);
		s.type = shade->type;
		s.function = pdf_cove_shade_function(shade);
		s.outputs = s.function->outputs;
		s.numbers[0] = shade->u.f.domain[0][0];
		s.numbers[1] = shade->u.f.domain[1][0];
		s.numbers[2] = shade->u.f.domain[0][1];
		s.numbers[3] = shade->u.f.domain[1][1];
		s.matrix[0] = m.a; s.matrix[1] = m.b; s.matrix[2] = m.c;
		s.matrix[3] = m.d; s.matrix[4] = m.e; s.matrix[5] = m.f;
	}
	else if (!pdf_cove_read_gradient(ctx, p->default_cs, shade, &s))
		unfit(ctx);
	if (p->kernels->scene_shading(p->scene, &s) != p->shades_len)
		unfit(ctx);
	p->shades[p->shades_len] = fz_keep_shade(ctx, shade);
	return p->shades_len++;
}

static void
set_shade(fz_context *ctx, pdf_processor *proc, fz_cove_step what, fz_shade *shade)
{
	fz_matrix m = shade->matrix;
	STEP(what, record_shade(ctx, proc, shade), m.a, m.b, m.c, m.d, m.e, m.f);
}

static void s_SC_shade(fz_context *ctx, pdf_processor *proc, const char *name, fz_shade *shade) { set_shade(ctx, proc, FZ_COVE_STROKE_SHADING, shade); }
static void s_sc_shade(fz_context *ctx, pdf_processor *proc, const char *name, fz_shade *shade) { set_shade(ctx, proc, FZ_COVE_FILL_SHADING, shade); }
static void s_sh(fz_context *ctx, pdf_processor *proc, const char *name, fz_shade *shade) { STEP(FZ_COVE_SHADE, record_shade(ctx, proc, shade)); }

/* Forms */

static void
record_contents(fz_context *ctx, pdf_processor *proc, pdf_document *doc, pdf_obj *resources, pdf_obj *stream)
{
	scene_processor *p = (scene_processor *)proc;
	pdf_obj *spaces = pdf_dict_get(ctx, resources, PDF_NAME(ColorSpace));
	if (pdf_dict_get(ctx, spaces, PDF_NAME(DefaultRGB)) || pdf_dict_get(ctx, spaces, PDF_NAME(DefaultGray)))
		unfit(ctx);
	pdf_process_contents(ctx, proc, doc, resources, stream, &p->cookie, NULL);
	if (p->cookie.errors || p->cookie.incomplete)
		unfit(ctx);
}

static int
record_form(fz_context *ctx, pdf_processor *proc, pdf_obj *xobj)
{
	scene_processor *p = (scene_processor *)proc;
	fz_rect bbox = pdf_xobject_bbox(ctx, xobj);
	pdf_obj *resources = pdf_xobject_resources(ctx, xobj);
	int num = pdf_to_num(ctx, xobj);
	int group = pdf_xobject_transparency(ctx, xobj);
	double v[8] = { num, bbox.x0, bbox.y0, bbox.x1, bbox.y1, group };
	int form;

	if (num <= 0 || pdf_dict_get(ctx, xobj, PDF_NAME(OC)))
		unfit(ctx);
	if (group)
	{
		fz_colorspace *cs = pdf_xobject_colorspace(ctx, xobj);
		int plain = !cs || pdf_cove_is_plain(ctx, p->default_cs, cs);
		fz_drop_colorspace(ctx, cs);
		if (!plain)
			unfit(ctx);
		v[6] = pdf_xobject_isolated(ctx, xobj);
		v[7] = pdf_xobject_knockout(ctx, xobj);
	}
	form = step(ctx, proc, FZ_COVE_BEGIN_FORM, v, 8);
	if (form != FZ_COVE_NEW)
		return form;
	if (!resources && proc->rstack)
		resources = proc->rstack->resources;
	record_contents(ctx, proc, pdf_get_bound_document(ctx, xobj), resources, xobj);
	return step(ctx, proc, FZ_COVE_END_FORM, NULL, 0);
}

static int
record_pattern(fz_context *ctx, pdf_processor *proc, pdf_pattern *pat)
{
	fz_matrix m = pat->matrix;
	int num = pdf_to_num(ctx, pat->contents);
	const double begin[] = { num, pat->bbox.x0, pat->bbox.y0, pat->bbox.x1, pat->bbox.y1, !pat->ismask };
	int cell;

	if (num <= 0)
		unfit(ctx);
	cell = step(ctx, proc, FZ_COVE_BEGIN_CELL, begin, nelem(begin));
	if (cell == FZ_COVE_NEW)
	{
		record_contents(ctx, proc, pat->document, pat->resources, pat->contents);
		cell = step(ctx, proc, FZ_COVE_END_FORM, NULL, 0);
	}
	{
		const double v[] = { cell, m.a, m.b, m.c, m.d, m.e, m.f, pat->xstep, pat->ystep, !pat->ismask };
		return step(ctx, proc, FZ_COVE_PATTERN, v, nelem(v));
	}
}

static void
s_Do_form(fz_context *ctx, pdf_processor *proc, const char *name, pdf_obj *xobj)
{
	int form = record_form(ctx, proc, xobj);
	fz_matrix m = pdf_xobject_matrix(ctx, xobj);
	STEP(FZ_COVE_PLACE, form, m.a, m.b, m.c, m.d, m.e, m.f);
}

static void
s_gs_SMask(fz_context *ctx, pdf_processor *proc, pdf_obj *smask, fz_colorspace *cs, float *bc, int luminosity, pdf_obj *tr)
{
	fz_matrix m;
	int i, form;

	if (!smask)
	{
		step(ctx, proc, FZ_COVE_MASK, NULL, 0);
		return;
	}
	if (tr || (cs && !pdf_cove_is_plain(ctx, ((scene_processor *)proc)->default_cs, cs)) || !pdf_xobject_transparency(ctx, smask))
		unfit(ctx);
	for (i = 0; luminosity && i < (cs ? fz_colorspace_n(ctx, cs) : 1); i++)
		if (bc[i] != 0)
			unfit(ctx);
	form = record_form(ctx, proc, smask);
	m = pdf_xobject_matrix(ctx, smask);
	STEP(FZ_COVE_MASK, form, luminosity, m.a, m.b, m.c, m.d, m.e, m.f);
}

/* What a scene does not hold */

static void
s_BDC(fz_context *ctx, pdf_processor *proc, const char *tag, pdf_obj *raw, pdf_obj *cooked)
{
	if (!strcmp(tag, "OC"))
		unfit(ctx);
}

static void s_Tj(fz_context *ctx, pdf_processor *proc, char *str, size_t len) { unfit(ctx); }
static void s_TJ(fz_context *ctx, pdf_processor *proc, pdf_obj *array) { unfit(ctx); }
static void s_dquote(fz_context *ctx, pdf_processor *proc, float aw, float ac, char *str, size_t len) { unfit(ctx); }
static void s_K(fz_context *ctx, pdf_processor *proc, float c, float m, float y, float k) { unfit(ctx); }
static void s_image(fz_context *ctx, pdf_processor *proc, const char *name, fz_image *image) { unfit(ctx); }
static void s_BI(fz_context *ctx, pdf_processor *proc, fz_image *image, const char *name) { unfit(ctx); }

static void
drop_scene_processor(fz_context *ctx, pdf_processor *proc)
{
	scene_processor *p = (scene_processor *)proc;
	while (p->shades_len > 0)
		fz_drop_shade(ctx, p->shades[--p->shades_len]);
	fz_free(ctx, p->shades);
	if (p->scene)
		p->kernels->drop_scene(p->scene);
	pdf_drop_document(ctx, p->doc);
}

static scene_processor *
new_scene_processor(fz_context *ctx, pdf_document *doc, fz_default_colorspaces *default_cs)
{
	scene_processor *p = pdf_new_processor(ctx, sizeof *p);
	pdf_processor *proc = &p->super;

	p->super.drop_processor = drop_scene_processor;
	p->doc = pdf_keep_document(ctx, doc);
	p->default_cs = default_cs;
	p->kernels = ctx->cove_target->kernels;
	p->scene = p->kernels->new_scene();
	p->super.usage = "View";

	proc->op_w = s_w; proc->op_j = s_j; proc->op_J = s_J; proc->op_M = s_M; proc->op_d = s_d;
	proc->op_gs_BM = s_gs_BM; proc->op_gs_ca = s_gs_ca; proc->op_gs_CA = s_gs_CA; proc->op_gs_SMask = s_gs_SMask;
	proc->op_gs_OP = s_gs_OP; proc->op_gs_op = s_gs_OP;
	proc->op_q = s_q; proc->op_Q = s_Q; proc->op_cm = s_cm;
	proc->op_m = s_m; proc->op_l = s_l; proc->op_c = s_c; proc->op_v = s_v; proc->op_y = s_y; proc->op_h = s_h; proc->op_re = s_re;
	proc->op_S = s_S; proc->op_s = s_s; proc->op_F = s_f; proc->op_f = s_f; proc->op_fstar = s_fstar;
	proc->op_B = s_B; proc->op_Bstar = s_Bstar; proc->op_b = s_b; proc->op_bstar = s_bstar; proc->op_n = s_n;
	proc->op_W = s_W; proc->op_Wstar = s_Wstar;
	proc->op_Tj = s_Tj; proc->op_TJ = s_TJ; proc->op_squote = s_Tj; proc->op_dquote = s_dquote;
	proc->op_CS = s_CS; proc->op_cs = s_cs;
	proc->op_SC_pattern = s_SC_pattern; proc->op_sc_pattern = s_sc_pattern;
	proc->op_SC_shade = s_SC_shade; proc->op_sc_shade = s_sc_shade;
	proc->op_SC_color = s_SC; proc->op_sc_color = s_sc;
	proc->op_G = s_G; proc->op_g = s_g; proc->op_RG = s_RG; proc->op_rg = s_rg; proc->op_K = s_K; proc->op_k = s_K;
	proc->op_BI = s_BI; proc->op_sh = s_sh; proc->op_Do_image = s_image; proc->op_Do_form = s_Do_form;
	proc->op_BDC = s_BDC;
	return p;
}

/* Below this many groups, or patterns inside patterns, drawing each one is
 * as well. */
#define WORTH_A_SCENE 64

static int
holds(fz_context *ctx, pdf_obj *resources, pdf_obj *kind, pdf_obj *subtype)
{
	pdf_obj *dict = pdf_dict_get(ctx, resources, kind);
	int i, n = fz_mini(pdf_dict_len(ctx, dict), 100);
	for (i = 0; i < n; i++)
		if (!subtype || pdf_name_eq(ctx, pdf_dict_get(ctx, pdf_dict_get_val(ctx, dict, i), PDF_NAME(Subtype)), subtype))
			return 1;
	return 0;
}

/* Draws the form or pattern numbered `root` in the scene. */
static int
draw_scene(fz_context *ctx, scene_processor *p, fz_device *dev, int root, double worth, fz_rect area, fz_matrix ctm, fz_color_params params)
{
	fz_irect box = pdf_cove_visible_pixels(ctx, dev, area);
	fz_pixmap *pix;
	double m[6];
	int done = 0;

	if (p->kernels->scene_work(p->scene, root) < worth)
		return 0;
	if (fz_is_empty_irect(box))
		return 1;
	pdf_cove_to_pixels(ctx, m, ctm, box);
	pix = pdf_cove_new_pixels(ctx, box);
	fz_try(ctx)
	{
		done = p->kernels->scene_draw(p->scene, root, m, pix->w, pix->h, pix->samples);
		if (done)
			pdf_cove_fill_pixels(ctx, dev, pix, 1, params);
	}
	fz_always(ctx)
		fz_drop_pixmap(ctx, pix);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

/* A form that could not become a scene is not tried again on this page. */
static int
was_declined(fz_context *ctx, int num)
{
	fz_cove_target *target = ctx->cove_target;
	int i;
	for (i = 0; i < (int)nelem(target->declined); i++)
		if (target->declined[i] == num)
			return 1;
	return 0;
}

static void
decline(fz_context *ctx, int num)
{
	fz_cove_target *target = ctx->cove_target;
	target->declined[target->next_declined++ % nelem(target->declined)] = num;
}

/* Only self-contained vector fills can be played back under another page's
 * graphics state. Check the small vocabulary here, but let the usual processor
 * build the list, including all paths and colors. */
static int
plain_fills(fz_context *ctx, fz_stream *stm, pdf_lexbuf *buf)
{
	int rgb = 0, saved[16], depth = 0, args = 0, fills = 0, path = 0;
	for (int i = 0; i < 64000; ++i)
	{
		pdf_token tok = pdf_lex(ctx, stm, buf);
		const char *op = buf->scratch;
		if (tok == PDF_TOK_EOF)
			return !stm->error && fills && !depth && !args && !path;
		if ((tok == PDF_TOK_INT || tok == PDF_TOK_REAL) && args < 6)
		{
			++args;
			continue;
		}
		if (tok == PDF_TOK_NAME && !path && !args && !strcmp(op, "DeviceRGB") &&
			pdf_lex(ctx, stm, buf) == PDF_TOK_KEYWORD && !strcmp(buf->scratch, "cs"))
		{
			rgb = 1;
			continue;
		}
		if (tok != PDF_TOK_KEYWORD)
			return 0;
		if (args == 0 && !path && !strcmp(op, "q") && depth < (int)nelem(saved))
			saved[depth++] = rgb;
		else if (args == 0 && !path && !strcmp(op, "Q") && depth)
			rgb = saved[--depth];
		else if (args == 3 && !path && (!strcmp(op, "rg") || (rgb && (!strcmp(op, "sc") || !strcmp(op, "scn")))))
			rgb = 1;
		else if ((args == 2 && !strcmp(op, "m")) || (args == 4 && !strcmp(op, "re")))
			path = 1;
		else if (path && args == 0 && rgb && (!strcmp(op, "f") || !strcmp(op, "f*") || !strcmp(op, "F")))
		{
			++fills;
			path = 0;
		}
		else if (!path || !((args == 2 && !strcmp(op, "l")) || (args == 6 && !strcmp(op, "c")) ||
			(args == 4 && (!strcmp(op, "v") || !strcmp(op, "y"))) || (!args && !strcmp(op, "h"))))
			return 0;
		args = 0;
	}
	return 0;
}

typedef struct
{
	fz_storable storable;
	fz_display_list *list;
} vector_form;

static void
drop_vector_form(fz_context *ctx, fz_storable *item)
{
	vector_form *form = (vector_form *)item;
	fz_drop_display_list(ctx, form->list);
	fz_free(ctx, form);
}

static int
run_vector_form(fz_context *ctx, fz_device *dev, fz_default_colorspaces *cs, pdf_document *doc, pdf_obj *obj, fz_matrix ctm, fz_color_params params)
{
	fz_cove_target *target = ctx->cove_target;
	vector_form *form;
	fz_stream *stm = NULL;
	pdf_processor *proc = NULL;
	fz_device *rec = NULL;
	pdf_lexbuf buf;
	int done = 0;
	int64_t packed = pdf_dict_get_int64(ctx, obj, PDF_NAME(Length));
	if (doc->crypt || doc->local_xref || doc->num_incremental_sections || doc->xref_base || doc->repair_attempted ||
		memcmp(&params, &fz_default_color_params, sizeof params) || !pdf_cove_is_plain(ctx, cs, fz_device_rgb(ctx)) ||
		packed < 4096 || packed > 1024 * 1024)
		return 0;
	form = pdf_find_item(ctx, drop_vector_form, obj);
	fz_var(form);
	fz_var(stm);
	fz_var(proc);
	fz_var(rec);
	pdf_lexbuf_init(ctx, &buf, PDF_LEXBUF_SMALL);
	fz_try(ctx)
	{
		if (!form)
		{
			stm = pdf_open_stream(ctx, obj);
			if (plain_fills(ctx, stm, &buf))
			{
				form = fz_malloc_struct(ctx, vector_form);
				FZ_INIT_STORABLE(form, 1, drop_vector_form);
				form->list = fz_new_display_list(ctx, pdf_xobject_bbox(ctx, obj));
				rec = fz_new_list_device(ctx, form->list);
				ctx->cove_target = NULL;
				proc = pdf_new_run_processor(ctx, doc, rec, fz_identity, -1, "View", NULL, cs, NULL, NULL, NULL);
				pdf_process_contents(ctx, proc, doc, NULL, obj, NULL, NULL);
				pdf_close_processor(ctx, proc);
				fz_close_device(ctx, rec);
				ctx->cove_target = target;
				pdf_store_item(ctx, obj, form, sizeof *form + fz_cove_list_size(form->list));
			}
		}
		if (form)
		{
			fz_run_display_list(ctx, form->list, dev, ctm, fz_infinite_rect, NULL);
			done = 1;
		}
	}
	fz_always(ctx)
	{
		ctx->cove_target = target;
		pdf_drop_processor(ctx, proc);
		fz_drop_device(ctx, rec);
		fz_drop_stream(ctx, stm);
		pdf_lexbuf_fin(ctx, &buf);
		if (form)
			fz_drop_storable(ctx, &form->storable);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

int
pdf_cove_run_form(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, pdf_document *doc, pdf_obj *xobj, pdf_obj *resources, fz_matrix ctm, fz_color_params params, int plain)
{
	scene_processor *p;
	int num = pdf_to_num(ctx, xobj);
	int done = 0;

	if (!ctx->cove_target || !ctx->cove_target->kernels->new_scene || num <= 0 || params.op || was_declined(ctx, num))
		return 0;
	if (plain && run_vector_form(ctx, dev, default_cs, doc, xobj, ctm, params))
		return 1;
	if (!holds(ctx, resources, PDF_NAME(XObject), PDF_NAME(Form)))
		return 0;

	p = new_scene_processor(ctx, doc, default_cs);
	fz_try(ctx)
	{
		int form = record_form(ctx, &p->super, xobj);
		done = draw_scene(ctx, p, dev, form, WORTH_A_SCENE, fz_transform_rect(pdf_xobject_bbox(ctx, xobj), ctm), ctm, params);
	}
	fz_always(ctx)
		pdf_drop_processor(ctx, &p->super);
	fz_catch(ctx)
	{
		if (fz_caught(ctx) != FZ_ERROR_ABORT)
			fz_rethrow(ctx);
		fz_ignore_error(ctx);
	}
	if (!done)
		decline(ctx, num);
	return done;
}

int
pdf_cove_run_pattern(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, pdf_pattern *pat, fz_rect area, fz_matrix ctm, int n, const float *color, fz_color_params params)
{
	scene_processor *p;
	int num = pdf_to_num(ctx, pat->contents);
	int done = 0;

	if (!ctx->cove_target || !ctx->cove_target->kernels->new_scene || num <= 0 || params.op || was_declined(ctx, num))
		return 0;
	if (!holds(ctx, pat->resources, PDF_NAME(Pattern), NULL))
		return 0;

	p = new_scene_processor(ctx, pat->document, default_cs);
	fz_try(ctx)
	{
		pdf_processor *proc = &p->super;
		fz_rect box = fz_transform_rect(area, fz_invert_matrix(ctm));
		STEP(FZ_COVE_BEGIN_FORM, -1, box.x0, box.y0, box.x1, box.y1, 0, 0, 0);
		set_pattern(ctx, proc, FZ_COVE_FILL_PATTERN, pat, n, color);
		s_re(ctx, proc, box.x0, box.y0, box.x1 - box.x0, box.y1 - box.y0);
		s_f(ctx, proc);
		done = draw_scene(ctx, p, dev, step(ctx, proc, FZ_COVE_END_FORM, NULL, 0), WORTH_A_SCENE, area, ctm, params);
	}
	fz_always(ctx)
		pdf_drop_processor(ctx, &p->super);
	fz_catch(ctx)
	{
		if (fz_caught(ctx) != FZ_ERROR_ABORT)
			fz_rethrow(ctx);
		fz_ignore_error(ctx);
	}
	if (!done)
		decline(ctx, num);
	return done;
}

/* Dashed lines whose dashes are too small to see, drawn together so that no
 * seams show between neighbors. */

typedef struct
{
	fz_path *path;
	fz_stroke_state *stroke;
	fz_matrix ctm;
	fz_colorspace *cs;
	float color[3];
	float alpha;
	fz_color_params params;
} pending_line;

struct fz_cove_pending
{
	pdf_document *doc;
	fz_default_colorspaces *default_cs;
	fz_rect area;
	pending_line *lines;
	int len, cap;
};

#define MOST_LINES 20000

static void
drop_pending_lines(fz_context *ctx, fz_cove_pending *pending)
{
	while (pending->len > 0)
	{
		pending_line *line = &pending->lines[--pending->len];
		fz_drop_path(ctx, line->path);
		fz_drop_stroke_state(ctx, line->stroke);
		fz_drop_colorspace(ctx, line->cs);
	}
	fz_free(ctx, pending->lines);
	fz_drop_default_colorspaces(ctx, pending->default_cs);
	pdf_drop_document(ctx, pending->doc);
	fz_free(ctx, pending);
}

static void path_m(fz_context *ctx, void *proc, float x, float y) { s_m(ctx, proc, x, y); }
static void path_l(fz_context *ctx, void *proc, float x, float y) { s_l(ctx, proc, x, y); }
static void path_h(fz_context *ctx, void *proc) { s_h(ctx, proc); }
static void path_c(fz_context *ctx, void *proc, float x1, float y1, float x2, float y2, float x3, float y3) { s_c(ctx, proc, x1, y1, x2, y2, x3, y3); }

static const fz_path_walker scene_path_walker = { path_m, path_l, path_c, path_h };

static void
record_line(fz_context *ctx, pdf_processor *proc, const pending_line *line)
{
	const fz_stroke_state *stroke = line->stroke;
	fz_matrix m = line->ctm;
	double v[33];
	int i;

	s_q(ctx, proc);
	s_cm(ctx, proc, m.a, m.b, m.c, m.d, m.e, m.f);
	s_w(ctx, proc, stroke->linewidth);
	s_J(ctx, proc, stroke->dash_cap);
	s_j(ctx, proc, stroke->linejoin);
	s_M(ctx, proc, stroke->miterlimit);
	v[0] = stroke->dash_phase;
	for (i = 0; i < stroke->dash_len; i++)
		v[i + 1] = stroke->dash_list[i];
	step(ctx, proc, FZ_COVE_DASH, v, stroke->dash_len + 1);
	s_SC(ctx, proc, fz_colorspace_n(ctx, line->cs), (float *)line->color);
	s_gs_CA(ctx, proc, line->alpha);
	fz_walk_path(ctx, line->path, &scene_path_walker, proc);
	s_S(ctx, proc);
	s_Q(ctx, proc);
}

static void
draw_pending_lines(fz_context *ctx, fz_device *dev, fz_cove_pending *pending)
{
	scene_processor *p = NULL;
	int i, done = 0;

	fz_var(p);
	fz_var(done);

	fz_try(ctx)
	{
		if (ctx->cove_target)
		{
			pdf_processor *proc;
			fz_rect box = pending->area;
			p = new_scene_processor(ctx, pending->doc, pending->default_cs);
			proc = &p->super;
			STEP(FZ_COVE_BEGIN_FORM, -1, box.x0, box.y0, box.x1, box.y1, 0, 0, 0);
			for (i = 0; i < pending->len; i++)
				record_line(ctx, proc, &pending->lines[i]);
			done = draw_scene(ctx, p, dev, step(ctx, proc, FZ_COVE_END_FORM, NULL, 0), 0, box, fz_identity, pending->lines[0].params);
		}
	}
	fz_always(ctx)
	{
		if (p)
			pdf_drop_processor(ctx, &p->super);
	}
	fz_catch(ctx)
		fz_ignore_error(ctx);

	fz_try(ctx)
	{
		for (i = 0; !done && i < pending->len; i++)
		{
			pending_line *line = &pending->lines[i];
			fz_stroke_path(ctx, dev, line->path, line->stroke, line->ctm, line->cs, line->color, line->alpha, line->params);
		}
	}
	fz_always(ctx)
		drop_pending_lines(ctx, pending);
	fz_catch(ctx)
		fz_rethrow(ctx);
}

int
pdf_cove_stroke_path(fz_context *ctx, fz_device *dev, pdf_document *doc, fz_default_colorspaces *default_cs, fz_path *path, fz_stroke_state *stroke, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	fz_cove_target *target = ctx->cove_target;
	fz_cove_pending *pending;
	pending_line *line;
	double m[6];
	float period = 0;
	int i, n;

	if (!target || !target->kernels->new_scene || stroke->dash_len <= 0 || stroke->dash_len > 32 || params.op ||
		stroke->start_cap != stroke->dash_cap || stroke->end_cap != stroke->dash_cap || !pdf_cove_is_plain(ctx, default_cs, cs))
		return 0;
	for (i = 0; i < stroke->dash_len; i++)
		period += stroke->dash_list[i];
	pdf_cove_to_pixels(ctx, m, ctm, target->box);
	/* The same limit as the kernel's: a 64th of a pixel. */
	if (!(period * fz_max(fabs(m[0]) + fabs(m[2]), fabs(m[1]) + fabs(m[3])) < 1 / 64.0))
		return 0;

	pending = dev->pending;
	if (!pending)
	{
		/* Lines that never come in a row are not worth a picture each. */
		if (target->pictures >= 16)
			return 0;
		target->pictures++;
		pending = fz_malloc_struct(ctx, fz_cove_pending);
		pending->doc = pdf_keep_document(ctx, doc);
		pending->default_cs = default_cs ? fz_keep_default_colorspaces(ctx, default_cs) : NULL;
		pending->area = fz_empty_rect;
		dev->pending = pending;
		dev->draw_pending = draw_pending_lines;
		dev->drop_pending = drop_pending_lines;
	}
	if (pending->len >= MOST_LINES)
		return 0;
	if (pending->len == pending->cap)
	{
		int cap = pending->cap ? 2 * pending->cap : 64;
		pending->lines = fz_realloc_array(ctx, pending->lines, cap, pending_line);
		pending->cap = cap;
	}
	line = &pending->lines[pending->len++];
	line->path = fz_keep_path(ctx, path);
	line->stroke = fz_keep_stroke_state(ctx, stroke);
	line->ctm = ctm;
	line->cs = fz_keep_colorspace(ctx, cs);
	n = fz_colorspace_n(ctx, cs);
	for (i = 0; i < 3; i++)
		line->color[i] = i < n ? color[i] : 0;
	line->alpha = alpha;
	line->params = params;
	pending->area = fz_union_rect(pending->area, fz_bound_path(ctx, path, stroke, ctm));
	return 1;
}
