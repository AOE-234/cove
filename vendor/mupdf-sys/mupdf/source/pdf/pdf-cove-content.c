/* Cove: very long page contents. A kernel reads them on many threads and draws
 * what is simple; MuPDF interprets the rest, see mupdf/fitz/cove.h. */

#include "mupdf/fitz.h"
#include "mupdf/pdf.h"

#include "pdf-cove.h"

#include <string.h>

/* Compressed bytes, all parts together. MuPDF is quick enough with less. */
#define LONG_CONTENTS (2 << 20)

typedef struct
{
	fz_context *ctx;
	pdf_processor *proc;
	pdf_csi *csi;
	pdf_cove_read_fn *read;
	fz_device *dev;
	/* No error may pass through the kernel. */
	int error;
	char message[256];
} contents_reader;

static void
note_error(contents_reader *r)
{
	fz_context *ctx = r->ctx;
	r->error = fz_caught(ctx);
	fz_strlcpy(r->message, fz_caught_message(ctx), sizeof r->message);
	fz_ignore_error(ctx);
}

static int
read_some(void *arg, const unsigned char *data, size_t length)
{
	contents_reader *r = arg;
	fz_context *ctx = r->ctx;

	if (length > 0)
	{
		fz_try(ctx)
			r->read(ctx, r->proc, r->csi, data, length);
		fz_catch(ctx)
			note_error(r);
	}
	return !r->error;
}

static int
read_state(void *arg, fz_cove_state *state)
{
	contents_reader *r = arg;
	return pdf_cove_run_state(r->ctx, r->proc, state, &r->dev);
}

typedef struct
{
	void *font;
	double advance;
} glyph_reader;

static int
read_glyph(fz_context *ctx, void *arg, const fz_cove_path *steps)
{
	glyph_reader *g = arg;
	ctx->cove_target->kernels->glyph(g->font, g->advance, steps);
	return 1;
}

static int
read_glyphs(fz_context *ctx, pdf_font_desc *desc, void *font)
{
	const double identity[6] = { 1, 0, 0, 1, 0, 0 };
	const fz_cove_path nothing = { "", 0, identity, 0 };
	glyph_reader g = { font, 0 };
	fz_path *path = NULL;
	int code;

	/* Only fonts with outlines. */
	if (!desc->encoding || desc->wmode || !desc->font || desc->font->t3procs || !fz_font_ft_face(ctx, desc->font))
		return 0;

	fz_var(path);
	fz_try(ctx)
	{
		for (code = 0; code < 256; code++)
		{
			unsigned char byte = code;
			unsigned int cpt;
			int length = pdf_decode_cmap(desc->encoding, &byte, &byte + 1, &cpt);
			int cid = pdf_lookup_cmap(desc->encoding, cpt);
			/* Other bytes may begin a longer code. */
			g.advance = -1e9;
			if (length == 1 && cpt == (unsigned int)code && cid >= 0)
			{
				g.advance = pdf_lookup_hmtx(ctx, desc, cid).w * 0.001;
				path = fz_outline_glyph(ctx, desc->font, pdf_font_cid_to_gid(ctx, desc, cid), fz_identity);
			}
			if (path)
				pdf_cove_read_path(ctx, path, identity, 0, read_glyph, &g);
			else
				ctx->cove_target->kernels->glyph(font, g.advance, &nothing);
			fz_drop_path(ctx, path);
			path = NULL;
		}
	}
	fz_always(ctx)
		fz_drop_path(ctx, path);
	fz_catch(ctx)
		fz_rethrow(ctx);
	return 1;
}

static int
read_font(void *arg, const char *name, void *font)
{
	contents_reader *r = arg;
	fz_context *ctx = r->ctx;
	pdf_font_desc *desc = NULL;
	int done = 0;

	fz_var(desc);
	fz_try(ctx)
	{
		pdf_obj *obj = pdf_lookup_resource(ctx, r->proc->rstack, PDF_NAME(Font), name);
		if (obj)
		{
			desc = pdf_load_font(ctx, r->csi->doc, r->proc->rstack, obj);
			done = read_glyphs(ctx, desc, font);
		}
	}
	fz_always(ctx)
		pdf_drop_font(ctx, desc);
	fz_catch(ctx)
		fz_ignore_error(ctx);
	return done;
}

static int
read_picture(void *arg, const unsigned char *rgba)
{
	contents_reader *r = arg;
	fz_context *ctx = r->ctx;
	fz_pixmap *pix = NULL;

	fz_var(pix);
	fz_try(ctx)
	{
		int y;
		pix = pdf_cove_new_pixels(ctx, ctx->cove_target->box);
		for (y = 0; y < pix->h; y++)
			memcpy(pix->samples + y * (size_t)pix->stride, rgba + y * (size_t)pix->w * 4, (size_t)pix->w * 4);
		pdf_cove_fill_pixels(ctx, r->dev, pix, 1, fz_default_color_params);
	}
	fz_always(ctx)
		fz_drop_pixmap(ctx, pix);
	fz_catch(ctx)
		note_error(r);
	return !r->error;
}

/* The bytes of each part: those of long ones as they are in the file, of short
 * ones decoded. */
static int
load_parts(fz_context *ctx, pdf_document *doc, pdf_obj *contents, fz_cove_bytes *parts, fz_buffer **buffers, int count)
{
	size_t all = 0;
	int i;

	for (i = 0; i < count; i++)
	{
		pdf_obj *obj = pdf_is_array(ctx, contents) ? pdf_array_get(ctx, contents, i) : contents;
		pdf_obj *filter = pdf_dict_get(ctx, obj, PDF_NAME(Filter));
		parts[i].data = pdf_is_stream(ctx, obj) ? pdf_cove_raw_stream(ctx, doc, pdf_to_num(ctx, obj), &parts[i].length) : NULL;
		if (!parts[i].data)
			return 0;
		all += parts[i].length;
		if (pdf_array_len(ctx, filter) == 1)
			filter = pdf_array_get(ctx, filter, 0);
		if (pdf_dict_get(ctx, obj, PDF_NAME(DecodeParms)))
			parts[i].flate = 0;
		else
			parts[i].flate = pdf_name_eq(ctx, filter, PDF_NAME(FlateDecode)) || pdf_name_eq(ctx, filter, PDF_NAME(Fl));
		if (!parts[i].flate && filter && parts[i].length >= LONG_CONTENTS)
			return 0;
	}
	if (all < LONG_CONTENTS)
		return 0;
	for (i = 0; i < count; i++)
	{
		pdf_obj *obj = pdf_is_array(ctx, contents) ? pdf_array_get(ctx, contents, i) : contents;
		if (parts[i].flate && parts[i].length >= (1 << 16))
			continue;
		buffers[i] = pdf_load_stream(ctx, obj);
		parts[i].length = fz_buffer_storage(ctx, buffers[i], (unsigned char **)&parts[i].data);
		parts[i].flate = 0;
	}
	return 1;
}

int
pdf_cove_read_contents(fz_context *ctx, pdf_processor *proc, pdf_csi *csi, pdf_obj *contents, pdf_cove_read_fn *read)
{
	fz_cove_target *target = ctx->cove_target;
	contents_reader r = { ctx, proc, csi, read };
	const fz_cove_reader reader = { &r, read_some, read_state, read_font, read_picture };
	int count = pdf_is_array(ctx, contents) ? pdf_array_len(ctx, contents) : 1;
	fz_cove_bytes *parts = NULL;
	fz_buffer **buffers = NULL;
	fz_cove_state state;
	int i, done = 0;

	/* Shorter ones are the most common by far. */
	if (!target || !target->kernels->content || count > 1000 || !pdf_cove_run_state(ctx, proc, &state, &r.dev))
		return 0;

	fz_var(parts);
	fz_var(buffers);
	fz_try(ctx)
	{
		parts = fz_calloc(ctx, count + 1, sizeof *parts);
		buffers = fz_calloc(ctx, count + 1, sizeof *buffers);
		if (load_parts(ctx, csi->doc, contents, parts, buffers, count))
		{
			target->kernels->content(parts, count, target->box.x1 - target->box.x0, target->box.y1 - target->box.y0, &reader);
			done = 1;
		}
	}
	fz_always(ctx)
	{
		for (i = 0; buffers && i < count; i++)
			fz_drop_buffer(ctx, buffers[i]);
		fz_free(ctx, buffers);
		fz_free(ctx, parts);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	if (r.error)
		fz_throw(ctx, r.error, "%s", r.message);
	return done;
}
