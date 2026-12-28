/* Cove: marks drawn straight to pixels, see mupdf/fitz/cove.h. */

#include "mupdf/fitz.h"
#include "mupdf/pdf.h"

#include "pdf-cove.h"
#include "../../../wrapper/metal/cove_metal.h"

#include <string.h>

/* The pixels that a mark within `area` can change. Without a device, its clips
 * have cut `area` already. */
fz_irect
pdf_cove_visible_pixels(fz_context *ctx, fz_device *dev, fz_rect area)
{
	fz_cove_target *target = ctx->cove_target;
	const double *m = target->ctm;
	fz_matrix ctm = fz_make_matrix(m[0], m[1], m[2], m[3], m[4], m[5]);

	if (dev)
		area = fz_intersect_rect(area, fz_device_current_scissor(ctx, dev));
	area = fz_transform_rect(area, ctm);
	/* A clip or a group can reach a little past its own edge. */
	return fz_intersect_irect(fz_irect_from_rect(fz_expand_rect(area, 1)), target->box);
}

/* Puts `one` before what `m` does. */
static void
pre_concat(double *m, const double *one)
{
	const double a = m[0], b = m[1], c = m[2], d = m[3];
	m[0] = one[0] * a + one[1] * c;
	m[1] = one[0] * b + one[1] * d;
	m[2] = one[2] * a + one[3] * c;
	m[3] = one[2] * b + one[3] * d;
	m[4] += one[4] * a + one[5] * c;
	m[5] += one[4] * b + one[5] * d;
}

static void
pre_concat_matrix(double *m, fz_matrix one)
{
	const double numbers[6] = { one.a, one.b, one.c, one.d, one.e, one.f };
	pre_concat(m, numbers);
}

int
pdf_cove_invert(double *to, const double *m)
{
	double det = m[0] * m[3] - m[1] * m[2];
	if (!(det > 1e-300 || det < -1e-300))
		return 0;
	to[0] = m[3] / det;
	to[1] = -m[1] / det;
	to[2] = -m[2] / det;
	to[3] = m[0] / det;
	to[4] = (m[2] * m[5] - m[3] * m[4]) / det;
	to[5] = (m[1] * m[4] - m[0] * m[5]) / det;
	return 1;
}

/* From a space of the device to the pixels of `box`. */
void
pdf_cove_to_pixels(fz_context *ctx, double *m, fz_matrix ctm, fz_irect box)
{
	memcpy(m, ctx->cove_target->ctm, 6 * sizeof *m);
	pre_concat_matrix(m, ctm);
	m[4] -= box.x0;
	m[5] -= box.y0;
}

/* Finished pixels as a picture one to one, and its place. */
static fz_image *
new_exact_image(fz_context *ctx, fz_pixmap *pix, fz_matrix *place)
{
	fz_image *image;
	double m[6];

	if (!pdf_cove_invert(m, ctx->cove_target->ctm))
		return NULL;
	pre_concat_matrix(m, fz_make_matrix(pix->w, 0, 0, pix->h, pix->x, pix->y));
	*place = fz_make_matrix(m[0], m[1], m[2], m[3], m[4], m[5]);
	image = fz_new_image_from_pixmap(ctx, pix, NULL);
	image->cove_exact = 1;
	return image;
}

void
pdf_cove_fill_pixels(fz_context *ctx, fz_device *dev, fz_pixmap *pix, float alpha, fz_color_params params)
{
	fz_matrix place;
	fz_image *image = new_exact_image(ctx, pix, &place);

	if (!image)
		return;
	ctx->cove_target->finished = 1;
	fz_try(ctx)
		fz_fill_image(ctx, dev, image, place, alpha, params);
	fz_always(ctx)
		fz_drop_image(ctx, image);
	fz_catch(ctx)
		fz_rethrow(ctx);
}

void
pdf_cove_clip_pixels(fz_context *ctx, fz_device *dev, fz_pixmap *mask, fz_rect scissor)
{
	fz_matrix place;
	fz_image *image = new_exact_image(ctx, mask, &place);

	if (!image)
		fz_throw(ctx, FZ_ERROR_ARGUMENT, "a page of no size has no pixels");
	fz_try(ctx)
		fz_clip_image_mask(ctx, dev, image, place, scissor);
	fz_always(ctx)
		fz_drop_image(ctx, image);
	fz_catch(ctx)
		fz_rethrow(ctx);
}

/* Whether colors in `cs` are written to the page as they are. */
int
pdf_cove_is_plain(fz_context *ctx, fz_default_colorspaces *default_cs, fz_colorspace *cs)
{
	if (cs == fz_device_rgb(ctx))
		return fz_default_rgb(ctx, default_cs) == cs;
	return cs == fz_device_gray(ctx) && fz_default_gray(ctx, default_cs) == cs;
}

/* Function-based shadings */

struct fz_shade_program
{
	pdf_obj *dict;
	fz_buffer *source;
	fz_cove_function function;
	double matrix[6]; /* from its domain, without rounding */
	cove_ps4_program_t *gpu;
	int compiled;
};

static void
drop_program(fz_context *ctx, fz_shade_program *program)
{
	if (!program)
		return;
	pdf_drop_obj(ctx, program->dict);
	fz_drop_buffer(ctx, program->source);
	cove_ps4_free(program->gpu);
	fz_free(ctx, program);
}

const fz_cove_function *
pdf_cove_shade_function(const fz_shade *shade)
{
	return &shade->program->function;
}

static int
read_pairs(fz_context *ctx, pdf_obj *array, double *to, int pairs)
{
	int i;
	if (pdf_array_len(ctx, array) != 2 * pairs)
		return 0;
	for (i = 0; i < 2 * pairs; i++)
	{
		pdf_obj *item = pdf_array_get(ctx, array, i);
		if (!pdf_is_number(ctx, item))
			return 0;
		to[i] = pdf_to_double(ctx, item);
		if (i % 2 && !(to[i - 1] <= to[i]))
			return 0;
	}
	return 1;
}

static void
read_matrix(fz_context *ctx, pdf_obj *array, double *to)
{
	int i;
	for (i = 0; i < 6; i++)
		to[i] = pdf_array_len(ctx, array) == 6 ? pdf_to_double(ctx, pdf_array_get(ctx, array, i)) : i == 0 || i == 3;
}

int
pdf_cove_load_shade(fz_context *ctx, fz_shade *shade, pdf_obj *dict)
{
	fz_shade_program *program;
	pdf_obj *function = pdf_dict_get(ctx, dict, PDF_NAME(Function));
	pdf_obj *domain = pdf_dict_get(ctx, dict, PDF_NAME(Domain));
	int n = fz_colorspace_n(ctx, shade->colorspace);
	double area[4] = { 0, 1, 0, 1 };

	if (!ctx->cove_target || shade->use_background)
		return 0;
	if (!pdf_cove_is_plain(ctx, NULL, shade->colorspace))
		return 0;
	if (pdf_is_array(ctx, function) && pdf_array_len(ctx, function) == 1)
		function = pdf_array_get(ctx, function, 0);
	if (!pdf_is_stream(ctx, function) || pdf_dict_get_int(ctx, function, PDF_NAME(FunctionType)) != 4)
		return 0;
	if (domain && !read_pairs(ctx, domain, area, 2))
		return 0;

	program = fz_malloc_struct(ctx, fz_shade_program);
	fz_try(ctx)
	{
		fz_cove_function *f = &program->function;
		if (read_pairs(ctx, pdf_dict_get(ctx, function, PDF_NAME(Domain)), f->domain, 2) &&
			read_pairs(ctx, pdf_dict_get(ctx, function, PDF_NAME(Range)), f->range, n))
		{
			program->source = pdf_load_stream(ctx, function);
			f->length = fz_buffer_storage(ctx, program->source, (unsigned char **)&f->source);
			f->outputs = n;
			program->dict = pdf_keep_obj(ctx, dict);
			shade->program = program;
			shade->drop_program = drop_program;
			shade->u.f.matrix = pdf_dict_get_matrix(ctx, dict, PDF_NAME(Matrix));
			read_matrix(ctx, pdf_dict_get(ctx, dict, PDF_NAME(Matrix)), program->matrix);
			shade->u.f.domain[0][0] = area[0];
			shade->u.f.domain[1][0] = area[1];
			shade->u.f.domain[0][1] = area[2];
			shade->u.f.domain[1][1] = area[3];
		}
	}
	fz_always(ctx)
		if (!shade->program)
			drop_program(ctx, program);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return shade->program != NULL;
}

fz_pixmap *
pdf_cove_new_pixels(fz_context *ctx, fz_irect box)
{
	fz_pixmap *pix = fz_new_pixmap_with_bbox(ctx, fz_device_rgb(ctx), box, NULL, 1);
	memset(pix->samples, 0, (size_t)pix->stride * pix->h);
	return pix;
}

/* Beyond this many steps the graphics processor would hold up the display. */
#define GPU_STEPS 4e12

typedef struct
{
	fz_shade_program *program;
	const double *domain, *to_pixels;
	fz_pixmap *pix;
} gpu_shade;

static int
shade_on_gpu(void *arg)
{
	const gpu_shade *shade = arg;
	fz_shade_program *program = shade->program;
	fz_pixmap *pix = shade->pix;
	const fz_cove_function *f = &program->function;
	cove_metal_ps4_params_t params = { 0 };
	cove_ps4_stats_t stats;
	int i;

	if (!program->compiled)
	{
		float domain[4], range[2 * FZ_MAX_COLORS];
		for (i = 0; i < 4; i++)
			domain[i] = f->domain[i];
		for (i = 0; i < 2 * f->outputs; i++)
			range[i] = f->range[i];
		program->gpu = cove_ps4_compile_text((const char *)f->source, f->length, 2, f->outputs, domain, range);
		program->compiled = 1;
	}
	if (!program->gpu || !pdf_cove_invert(params.inv_mat, shade->to_pixels))
		return 0;
	cove_ps4_get_stats(program->gpu, &stats);
	if ((double)stats.estimated_ops_per_pixel * pix->w * pix->h > GPU_STEPS)
		return 0;
	params.width = pix->w;
	params.height = pix->h;
	params.stride_bytes = pix->stride;
	params.pix_format = COVE_PIX_RGBA8;
	params.colorspace = f->outputs == 1 ? COVE_CS_DEVICE_GRAY : COVE_CS_DEVICE_RGB;
	params.mode = COVE_PS4_MODE_AUTO;
	params.supersample = 1;
	for (i = 0; i < 4; i++)
		params.domain[i] = shade->domain[i];
	params.clip_to_domain = 1;
	return cove_metal_eval_ps4_shading(program->gpu, &params, pix->samples) == 1;
}

static int
fill_program(fz_context *ctx, fz_device *dev, fz_shade *shade, fz_matrix ctm, float alpha, fz_color_params params)
{
	fz_cove_target *target = ctx->cove_target;
	fz_irect box = pdf_cove_visible_pixels(ctx, dev, fz_bound_shade(ctx, shade, ctm));
	double m[6], domain[4];
	fz_pixmap *pix;
	int i, done = 0;

	if (fz_is_empty_irect(box))
		return 1;
	pdf_cove_to_pixels(ctx, m, ctm, box);
	pre_concat_matrix(m, shade->matrix);
	pre_concat(m, shade->program->matrix);

	for (i = 0; i < 4; i++)
		domain[i] = shade->u.f.domain[i % 2][i / 2];
	pix = pdf_cove_new_pixels(ctx, box);
	fz_try(ctx)
	{
		gpu_shade quick = { shade->program, domain, m, pix };
		done = target->kernels->shade(&shade->program->function, domain, m, pix->w, pix->h, pix->samples, shade_on_gpu, &quick);
		if (done)
			pdf_cove_fill_pixels(ctx, dev, pix, alpha, params);
	}
	fz_always(ctx)
		fz_drop_pixmap(ctx, pix);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

/* Meshes. MuPDF reads small ones faster than the threads would start. */

#define LARGE_MESH 200000 /* compressed bytes */

static int
fill_mesh(fz_context *ctx, fz_device *dev, fz_shade *shade, fz_matrix ctm, float alpha, fz_color_params params)
{
	fz_cove_target *target = ctx->cove_target;
	int n = fz_colorspace_n(ctx, shade->colorspace);
	double decode[4 + 2 * FZ_MAX_COLORS];
	fz_cove_mesh mesh;
	fz_irect box;
	fz_pixmap *pix;
	int i, done = 0;

	if (!target->kernels->mesh || shade->use_background || shade->function_stride)
		return 0;
	if (!shade->buffer || shade->buffer->params.type != FZ_IMAGE_FLATE || shade->buffer->params.u.flate.predictor > 1)
		return 0;
	mesh.length = fz_buffer_storage(ctx, shade->buffer->buffer, (unsigned char **)&mesh.data);
	if (mesh.length < LARGE_MESH)
		return 0;
	box = pdf_cove_visible_pixels(ctx, dev, fz_bound_shade(ctx, shade, ctm));
	if (fz_is_empty_irect(box))
		return 1;

	mesh.type = shade->type;
	mesh.per_row = shade->u.m.vprow;
	mesh.bits_flag = shade->u.m.bpflag;
	mesh.bits_coordinate = shade->u.m.bpcoord;
	mesh.bits_component = shade->u.m.bpcomp;
	mesh.decode = decode;
	mesh.pairs = 2 + n;
	decode[0] = shade->u.m.x0;
	decode[1] = shade->u.m.x1;
	decode[2] = shade->u.m.y0;
	decode[3] = shade->u.m.y1;
	for (i = 0; i < n; i++)
	{
		decode[4 + 2 * i] = shade->u.m.c0[i];
		decode[5 + 2 * i] = shade->u.m.c1[i];
	}
	pdf_cove_to_pixels(ctx, mesh.to_pixels, ctm, box);
	pre_concat_matrix(mesh.to_pixels, shade->matrix);

	pix = target->mesh_pixels;
	if (target->mesh == shade && !memcmp(target->mesh_to_pixels, mesh.to_pixels, sizeof mesh.to_pixels) &&
		pix->x == box.x0 && pix->y == box.y0 && pix->w == box.x1 - box.x0 && pix->h == box.y1 - box.y0)
	{
		/* Often it is drawn again, only blended or clipped in another way. */
		pdf_cove_fill_pixels(ctx, dev, pix, alpha, params);
		return 1;
	}

	pix = pdf_cove_new_pixels(ctx, box);
	fz_try(ctx)
	{
		done = target->kernels->mesh(&mesh, pix->w, pix->h, pix->samples);
		if (done)
		{
			fz_drop_shade(ctx, target->mesh);
			target->mesh = fz_keep_shade(ctx, shade);
			memcpy(target->mesh_to_pixels, mesh.to_pixels, sizeof mesh.to_pixels);
			fz_drop_pixmap(ctx, target->mesh_pixels);
			target->mesh_pixels = fz_keep_pixmap(ctx, pix);
			pdf_cove_fill_pixels(ctx, dev, pix, alpha, params);
		}
	}
	fz_always(ctx)
		fz_drop_pixmap(ctx, pix);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

void
pdf_cove_fill_shade(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, fz_shade *shade, fz_matrix ctm, float alpha, fz_color_params params)
{
	if (shade->program)
	{
		if (ctx->cove_target && !params.op && fz_is_infinite_rect(shade->bbox) &&
			pdf_cove_is_plain(ctx, default_cs, shade->colorspace) &&
			fill_program(ctx, dev, shade, ctm, alpha, params))
			return;
		pdf_sample_function_based_shading(ctx, shade, shade->program->dict);
		drop_program(ctx, shade->program);
		shade->program = NULL;
	}
	else if (shade->type >= FZ_MESH_TYPE4 && ctx->cove_target && !params.op && fz_is_infinite_rect(shade->bbox) &&
		pdf_cove_is_plain(ctx, default_cs, shade->colorspace) && fill_mesh(ctx, dev, shade, ctm, alpha, params))
		return;
	fz_fill_shade(ctx, dev, shade, ctm, alpha, params);
}

const unsigned char *
pdf_cove_raw_stream(fz_context *ctx, pdf_document *doc, int num, size_t *len)
{
	return ctx->cove_target ? pdf_cove_stream_in_file(ctx, doc, num, len) : NULL;
}

const unsigned char *
pdf_cove_stream_in_file(fz_context *ctx, pdf_document *doc, int num, size_t *len)
{
	const pdf_xref_entry *x;
	const unsigned char *data, *end;
	pdf_obj *dict;
	size_t size;
	int64_t length = 0;

	if (doc->crypt || num <= 0 || num >= pdf_xref_len(ctx, doc))
		return NULL;
	data = fz_cove_static_data(ctx, doc->file, &size);
	if (!data)
		return NULL;
	/* The entry itself comes last, when nothing else is left to read. */
	dict = pdf_load_object(ctx, doc, num);
	fz_try(ctx)
		length = pdf_dict_get_int64(ctx, dict, PDF_NAME(Length));
	fz_always(ctx)
		pdf_drop_obj(ctx, dict);
	fz_catch(ctx)
		fz_rethrow(ctx);
	x = pdf_cache_object(ctx, doc, num);
	/* MuPDF reads a mended file, whose places were found by searching. */
	if (doc->repair_attempted || !x || x->stm_ofs <= 0 || x->stm_buf || (uint64_t)x->stm_ofs >= size)
		return NULL;
	data += x->stm_ofs;
	size -= x->stm_ofs;
	if (length <= 0 || (uint64_t)length + 9 > size)
		return NULL;
	/* Otherwise /Length is not to be trusted. */
	for (end = data + length; end < data + length + 2 && (*end == '\r' || *end == '\n'); end++);
	if ((size_t)(end - data) + 9 > size || memcmp(end, "endstream", 9))
		return NULL;
	*len = length;
	return data;
}

/* Large images drawn small */

#define LARGE_IMAGE 10000000 /* in pixels; MuPDF holds smaller ones whole */

int
pdf_cove_fill_image(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, fz_image *image, fz_matrix ctm, float alpha, fz_color_params params)
{
	fz_cove_target *target = ctx->cove_target;
	fz_compressed_buffer *buffer;
	fz_cove_image source;
	fz_irect box;
	fz_pixmap *pix;
	double m[6];
	int done = 0;

	if (!target || !target->kernels->image || params.op || (int64_t)image->w * image->h < LARGE_IMAGE)
		return 0;
	if (image->use_colorkey || image->imagemask || !image->colorspace || !pdf_cove_is_plain(ctx, default_cs, image->colorspace))
		return 0;
	buffer = fz_compressed_image_buffer(ctx, image);
	if (!buffer || buffer->params.type != FZ_IMAGE_FLATE)
		return 0;
	if (buffer->params.u.flate.predictor > 1 &&
		(buffer->params.u.flate.columns != image->w || buffer->params.u.flate.colors != image->n || buffer->params.u.flate.bpc != image->bpc))
		return 0;

	memcpy(m, target->ctm, sizeof m);
	pre_concat_matrix(m, ctm);
	/* Turned by less than a hundredth of a pixel is upright. */
	if (fabs(m[1]) > 0.01 || fabs(m[2]) > 0.01)
		return 0;
	box = pdf_cove_visible_pixels(ctx, dev, fz_transform_rect(fz_unit_rect, ctm));
	if (fz_is_empty_irect(box))
		return 1;

	source.length = fz_buffer_storage(ctx, buffer->buffer, (unsigned char **)&source.data);
	source.width = image->w;
	source.height = image->h;
	source.components = image->n;
	source.bits = image->bpc;
	source.predictor = buffer->params.u.flate.predictor;
	source.decode = image->decode;
	source.x0 = m[4] - box.x0;
	source.x1 = source.x0 + m[0];
	source.y0 = m[5] - box.y0;
	source.y1 = source.y0 + m[3];

	pix = pdf_cove_new_pixels(ctx, box);
	fz_try(ctx)
	{
		done = target->kernels->image(&source, pix->w, pix->h, pix->samples);
		if (done)
			pdf_cove_fill_pixels(ctx, dev, pix, alpha, params);
	}
	fz_always(ctx)
		fz_drop_pixmap(ctx, pix);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

/* Crowded fills */

typedef struct
{
	double m[6];
	double x, y, x0, y0;
	double height; /* of all edges, in pixels */
	size_t count;
	/* NULL while only measuring. */
	char *steps;
	double *points;
	size_t length, numbers;
} path_reader;

static void
read_point(path_reader *r, float x, float y)
{
	double to_y = x * r->m[1] + y * r->m[3] + r->m[5];
	double to_x = x * r->m[0] + y * r->m[2] + r->m[4];
	r->height += fabs(to_y - r->y);
	r->x = to_x;
	r->y = to_y;
	if (r->points)
	{
		r->points[r->numbers] = to_x;
		r->points[r->numbers + 1] = to_y;
	}
	r->numbers += 2;
}

static void
read_step(path_reader *r, char step)
{
	if (r->steps)
		r->steps[r->length] = step;
	r->length++;
}

static void
read_moveto(fz_context *ctx, void *arg, float x, float y)
{
	path_reader *r = arg;
	double height = r->height;
	read_point(r, x, y);
	r->height = height;
	r->x0 = r->x;
	r->y0 = r->y;
	read_step(r, 'm');
}

static void
read_lineto(fz_context *ctx, void *arg, float x, float y)
{
	read_point(arg, x, y);
	read_step(arg, 'l');
}

static void
read_curveto(fz_context *ctx, void *arg, float x1, float y1, float x2, float y2, float x3, float y3)
{
	read_point(arg, x1, y1);
	read_point(arg, x2, y2);
	read_point(arg, x3, y3);
	read_step(arg, 'c');
}

static void
read_closepath(fz_context *ctx, void *arg)
{
	path_reader *r = arg;
	r->height += fabs(r->y0 - r->y);
	r->x = r->x0;
	r->y = r->y0;
	read_step(r, 'h');
}

static const fz_path_walker path_reader_walker = { read_moveto, read_lineto, read_curveto, read_closepath };

/* MuPDF follows every edge through 17 lines in each row it crosses. From this
 * many rows on, all edges together, the kernel is faster and more exact. */
#define CROWDED 2e7

int
pdf_cove_read_path(fz_context *ctx, const fz_path *path, const double *m, double least, pdf_cove_path_fn *fn, void *arg)
{
	path_reader r = { { 0 } };
	fz_cove_path steps;
	int done = 0;

	memcpy(r.m, m, sizeof r.m);
	fz_walk_path(ctx, path, &path_reader_walker, &r);
	if (!(r.height >= least))
		return 0;

	fz_var(r);
	fz_try(ctx)
	{
		r.steps = fz_malloc(ctx, r.length + 1);
		r.points = fz_malloc_array(ctx, r.numbers + 1, double);
		r.length = r.numbers = 0;
		r.height = 0;
		fz_walk_path(ctx, path, &path_reader_walker, &r);
		steps.steps = r.steps;
		steps.length = r.length;
		steps.points = r.points;
		steps.numbers = r.numbers;
		done = fn(ctx, arg, &steps);
	}
	fz_always(ctx)
	{
		fz_free(ctx, r.steps);
		fz_free(ctx, r.points);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}

typedef struct
{
	int even_odd;
	fz_pixmap *mask;
} crowd;

static int
crowd_coverage(fz_context *ctx, void *arg, const fz_cove_path *steps)
{
	crowd *c = arg;
	return ctx->cove_target->kernels->fill(steps, c->even_odd, c->mask->w, c->mask->h, c->mask->samples);
}

fz_pixmap *
pdf_cove_color_mask(fz_context *ctx, fz_pixmap *mask, const float *color, int n)
{
	fz_pixmap *pix = pdf_cove_new_pixels(ctx, fz_pixmap_bbox(ctx, mask));
	int rgb[3], i, x, y;

	for (i = 0; i < 3; i++)
		rgb[i] = fz_clamp(color[n == 1 ? 0 : i], 0, 1) * 255 + 0.5f;
	for (y = 0; y < pix->h; y++)
	{
		unsigned char *from = mask->samples + y * (size_t)mask->stride;
		unsigned char *to = pix->samples + y * (size_t)pix->stride;
		for (x = 0; x < pix->w; x++, to += 4)
		{
			int a = *from++;
			for (i = 0; i < 3; i++)
				to[i] = (rgb[i] * a + 127) / 255;
			to[3] = a;
		}
	}
	return pix;
}

int
pdf_cove_fill_path(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, const fz_path *path, int even_odd, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params)
{
	fz_cove_target *target = ctx->cove_target;
	fz_pixmap *mask = NULL, *pix = NULL;
	fz_irect box;
	double m[6];
	crowd c;
	int done = 0;

	if (!target || !target->kernels->fill || params.op || !pdf_cove_is_plain(ctx, default_cs, cs))
		return 0;
	if (fz_cove_path_steps(path) < 10000)
		return 0;
	box = pdf_cove_visible_pixels(ctx, dev, fz_bound_path(ctx, path, NULL, ctm));
	if (fz_is_empty_irect(box))
		return 1;
	pdf_cove_to_pixels(ctx, m, ctm, box);

	fz_var(mask);
	fz_var(pix);
	fz_try(ctx)
	{
		mask = fz_new_pixmap_with_bbox(ctx, NULL, box, NULL, 1);
		c.even_odd = even_odd;
		c.mask = mask;
		done = pdf_cove_read_path(ctx, path, m, CROWDED, crowd_coverage, &c);
		if (done)
		{
			pix = pdf_cove_color_mask(ctx, mask, color, fz_colorspace_n(ctx, cs));
			pdf_cove_fill_pixels(ctx, dev, pix, alpha, params);
		}
	}
	fz_always(ctx)
	{
		fz_drop_pixmap(ctx, mask);
		fz_drop_pixmap(ctx, pix);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	return done;
}
