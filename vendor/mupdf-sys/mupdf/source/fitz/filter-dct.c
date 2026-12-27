// Copyright (C) 2004-2023 Artifex Software, Inc.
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

#include <dispatch/dispatch.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <jpeglib.h>

#ifndef SHARE_JPEG
typedef void * backing_store_ptr;
#include "jmemcust.h"
#endif

typedef struct
{
	fz_stream *chain;
	fz_stream *jpegtables;
	fz_stream *curr_stm;
	fz_context *ctx;
	int color_transform;
	int invert_cmyk; /* has inverted CMYK polarity */
	int init;
	int stride;
	int l2factor;
	unsigned char *scanline;
	unsigned char *rp, *wp;
	int refilled;
	unsigned char *whole; /* Cove: all of the picture, if it was decoded in parts */
	struct jpeg_decompress_struct cinfo;
	struct jpeg_source_mgr srcmgr;
	struct jpeg_error_mgr errmgr;
	jmp_buf jb;
	char msg[JMSG_LENGTH_MAX];

	unsigned char buffer[4096];
} fz_dctd;

#ifdef SHARE_JPEG

#define JZ_DCT_STATE_FROM_CINFO(c) (fz_dctd *)((c)->client_data)

static void fz_dct_mem_init(struct jpeg_decompress_struct *cinfo, fz_dctd *state)
{
	cinfo->client_data = state;
}

#define fz_dct_mem_term(cinfo)

#else /* SHARE_JPEG */

#define JZ_DCT_STATE_FROM_CINFO(c) (fz_dctd *)(GET_CUST_MEM_DATA(c)->priv)

static void *
fz_dct_mem_alloc(j_common_ptr cinfo, size_t size)
{
	fz_dctd *state = JZ_DCT_STATE_FROM_CINFO(cinfo);
	return Memento_label(fz_malloc_no_throw(state->ctx, size), "dct_alloc");
}

static void
fz_dct_mem_free(j_common_ptr cinfo, void *object, size_t size)
{
	fz_dctd *state = JZ_DCT_STATE_FROM_CINFO(cinfo);
	fz_free(state->ctx, object);
}

static void
fz_dct_mem_init(struct jpeg_decompress_struct *cinfo, fz_dctd *state)
{
	jpeg_cust_mem_data *custmptr;
	custmptr = fz_malloc_struct(state->ctx, jpeg_cust_mem_data);
	if (!jpeg_cust_mem_init(custmptr, (void *) state, NULL, NULL, NULL,
				fz_dct_mem_alloc, fz_dct_mem_free,
				fz_dct_mem_alloc, fz_dct_mem_free, NULL))
	{
		fz_free(state->ctx, custmptr);
		fz_throw(state->ctx, FZ_ERROR_LIBRARY, "cannot initialize custom JPEG memory handler");
	}
	cinfo->client_data = custmptr;
}

static void
fz_dct_mem_term(struct jpeg_decompress_struct *cinfo)
{
	if (cinfo->client_data)
	{
		fz_dctd *state = JZ_DCT_STATE_FROM_CINFO(cinfo);
		fz_free(state->ctx, cinfo->client_data);
		cinfo->client_data = NULL;
	}
}

#endif /* SHARE_JPEG */

static void error_exit_dct(j_common_ptr cinfo)
{
	char msg[JMSG_LENGTH_MAX];
	fz_dctd *state = JZ_DCT_STATE_FROM_CINFO(cinfo);
	fz_context *ctx = state->ctx;
	cinfo->err->format_message(cinfo, msg);
	fz_throw(ctx, FZ_ERROR_LIBRARY, "jpeg error: %s", msg);
}

static void output_message_dct(j_common_ptr cinfo)
{
	/* swallow message */
}

static void init_source_dct(j_decompress_ptr cinfo)
{
	/* nothing to do */
}

static void term_source_dct(j_decompress_ptr cinfo)
{
	/* nothing to do */
}

static boolean fill_input_buffer_dct(j_decompress_ptr cinfo)
{
	static unsigned char eoi[2] = { 0xFF, JPEG_EOI };
	struct jpeg_source_mgr *src = cinfo->src;
	fz_dctd *state = JZ_DCT_STATE_FROM_CINFO(cinfo);
	fz_context *ctx = state->ctx;
	fz_stream *curr_stm = state->curr_stm;

	state->refilled = 1;
	curr_stm->rp = curr_stm->wp;
	fz_try(ctx)
	{
		src->bytes_in_buffer = fz_available(ctx, curr_stm, 1);
	}
	fz_catch(ctx)
	{
		/* Since fz_available swallows all other errors, the only errors that can
		 * bubble up to here are TRYLATER and exception stack overflow.
		 * Ignore this catastrophic failure and treat it as end of file.
		 * NOTE: We do NOT handle TRYLATER here.
		 */
		src->next_input_byte = eoi;
		src->bytes_in_buffer = 2;
		return 1;
	}

	src->next_input_byte = curr_stm->rp;

	if (src->bytes_in_buffer == 0)
	{
		fz_warn(state->ctx, "premature end of file in jpeg");
		src->next_input_byte = eoi;
		src->bytes_in_buffer = 2;
	}

	return 1;
}

static void skip_input_data_dct(j_decompress_ptr cinfo, long num_bytes)
{
	struct jpeg_source_mgr *src = cinfo->src;
	if (num_bytes > 0)
	{
		while ((size_t)num_bytes > src->bytes_in_buffer)
		{
			num_bytes -= (long)src->bytes_in_buffer;
			(void) src->fill_input_buffer(cinfo);
		}
		src->next_input_byte += num_bytes;
		src->bytes_in_buffer -= num_bytes;
	}
}

/* Invert CMYK polarity if it is a standalone JPEG file.
 * For JPEG images embedded in PDF files, the CMYK data is normal.
 * For JPEG images created by Photoshop, the CMYK data is inverted.
 */
static void invert_cmyk(unsigned char *p, int n)
{
	int i;
	for (i = 0; i < n; ++i)
		p[i] = 255 - p[i];
}

/* Cove: whole runs, not bytes. A scanned page is 11 MB here. */
static unsigned char *
take_scanline(fz_dctd *state, unsigned char *p, unsigned char *ep)
{
	size_t n = fz_minz(state->wp - state->rp, ep - p);
	memcpy(p, state->rp, n);
	state->rp += n;
	return p + n;
}

#ifndef SHARE_JPEG
/*
 * Cove: a JPEG with a restart marker after each row of blocks, as InDesign and
 * other programs write them, starts afresh at each. So every core can decode
 * some of the rows, each part as a picture of its own with the same header.
 * Anything unusual is left to the one decoder that has read the header.
 */

/* Rows of blocks between two places with the same marker number. */
#define ROWS_PER_PART 8
#define PARALLEL_FROM 32768 /* bytes, which take a third of a millisecond */
#define LARGEST_WHOLE (256 << 20)

typedef struct
{
	const unsigned char *head, *scan, *end;
	size_t head_len, height_at; /* the height is written there in the head */
	int height, color_transform, invert_cmyk, l2factor;
	size_t stride;
	unsigned char *samples;
	const unsigned char **part; /* where the data of each starts */
} dct_parts;

typedef struct
{
	struct jpeg_error_mgr err;
	jmp_buf jb;
	struct jpeg_source_mgr src;
	const unsigned char *next, *end;
} dct_part;

static void *part_alloc(j_common_ptr cinfo, size_t size)
{
	return malloc(size);
}

static void part_free(j_common_ptr cinfo, void *object, size_t size)
{
	free(object);
}

static void part_error(j_common_ptr cinfo)
{
	dct_part *part = (dct_part *)cinfo->err;
	longjmp(part->jb, 1);
}

static boolean part_fill(j_decompress_ptr cinfo)
{
	static const unsigned char eoi[2] = { 0xFF, JPEG_EOI };
	dct_part *part = (dct_part *)cinfo->err;

	/* The head is followed by the rows. */
	cinfo->src->next_input_byte = part->next ? part->next : eoi;
	cinfo->src->bytes_in_buffer = part->next ? part->end - part->next : 2;
	part->next = NULL;
	return 1;
}

static void
set_color_and_scale(j_decompress_ptr cinfo, int color_transform, int l2factor)
{
	/* default value is 1 if the image has components and 0 otherwise */
	if (color_transform < 0)
		color_transform = cinfo->num_components == 3;

	/* Adobe APP marker overrides ColorTransform from PDF */
	if (cinfo->saw_Adobe_marker)
		color_transform = cinfo->Adobe_transform;

	/* Disable JPEG color transformations if ColorTransform is 0.
	 * This is usually handled by libjpeg, but since PDF can override
	 * the default behavior if the Adobe APP marker is missing
	 * we must do it here as well.
	 */
	if (color_transform == 0)
	{
		if (cinfo->num_components == 3)
			cinfo->jpeg_color_space = JCS_RGB;
		if (cinfo->num_components == 4)
			cinfo->jpeg_color_space = JCS_CMYK;
	}

	cinfo->scale_num = 8/(1<<l2factor);
	cinfo->scale_denom = 8;
}

static int
decode_part(const dct_parts *all, int i)
{
	struct jpeg_decompress_struct cinfo = { 0 };
	jpeg_cust_mem_data memory;
	dct_part part = { 0 };
	int top = i * ROWS_PER_PART * 8;
	int height = fz_mini(all->height - top, ROWS_PER_PART * 8);
	unsigned char *head = malloc(all->head_len);
	unsigned char *row = all->samples + (size_t)(top >> all->l2factor) * all->stride;
	volatile int done = 0;

	if (!head)
		return 0;
	memcpy(head, all->head, all->head_len);
	head[all->height_at] = height >> 8;
	head[all->height_at + 1] = height;

	jpeg_cust_mem_init(&memory, NULL, NULL, NULL, NULL, part_alloc, part_free, part_alloc, part_free, NULL);
	cinfo.client_data = &memory;
	cinfo.err = jpeg_std_error(&part.err);
	part.err.error_exit = part_error;
	part.err.output_message = output_message_dct;
	if (!setjmp(part.jb))
	{
		jpeg_create_decompress(&cinfo);
		part.next = all->part[i];
		part.end = all->end;
		part.src.next_input_byte = head;
		part.src.bytes_in_buffer = all->head_len;
		part.src.init_source = init_source_dct;
		part.src.fill_input_buffer = part_fill;
		part.src.skip_input_data = skip_input_data_dct;
		part.src.resync_to_restart = jpeg_resync_to_restart;
		part.src.term_source = term_source_dct;
		cinfo.src = &part.src;

		jpeg_read_header(&cinfo, 1);
		set_color_and_scale(&cinfo, all->color_transform, all->l2factor);
		jpeg_start_decompress(&cinfo);
		if ((size_t)cinfo.output_width * cinfo.output_components == all->stride)
		{
			while (cinfo.output_scanline < cinfo.output_height)
			{
				jpeg_read_scanlines(&cinfo, &row, 1);
				if (all->invert_cmyk && cinfo.num_components == 4)
					invert_cmyk(row, (int)all->stride);
				row += all->stride;
			}
			done = 1;
		}
	}
	jpeg_destroy_decompress(&cinfo);
	free(head);
	return done;
}

/* After the header was read. `start` is where it began. Says whether the
 * picture is in state->whole. */
static int
decode_in_parts(fz_context *ctx, fz_dctd *state, const unsigned char *start)
{
	j_decompress_ptr cinfo = &state->cinfo;
	const unsigned char *scan = cinfo->src->next_input_byte;
	const unsigned char *end = scan + cinfo->src->bytes_in_buffer;
	dct_parts all = { start, scan, end, scan - start };
	const dct_parts *parts = &all; /* a block can not take an array */
	const unsigned char *p = start + 2;
	int k, widest = 1, rows, per_row, step, markers, seen = 0;
	__block atomic_int failed = 0;

	if (state->jpegtables || state->refilled || end - scan < PARALLEL_FROM)
		return 0;
	if (cinfo->progressive_mode || cinfo->arith_code || cinfo->data_precision != 8 ||
		cinfo->comps_in_scan != cinfo->num_components || cinfo->restart_interval == 0)
		return 0;
	for (k = 0; k < cinfo->num_components; k++)
	{
		/* Colors of half the height are smoothed over the edge of a row. */
		if (cinfo->comp_info[k].v_samp_factor != 1)
			return 0;
		widest = fz_maxi(widest, cinfo->comp_info[k].h_samp_factor);
	}
	if (cinfo->num_components == 1)
		widest = 1;

	/* Find the height in the header. */
	for (; p + 9 < scan && p[0] == 0xFF; p += 2 + (p[2] << 8 | p[3]))
	{
		if (p[1] == 0xC0 || p[1] == 0xC1)
			all.height_at = p + 5 - start;
		else if (p[1] >= 0xC0 && p[1] <= 0xCF && p[1] != 0xC4 && p[1] != 0xCC)
			return 0;
	}
	if (all.height_at == 0 || (start[all.height_at] << 8 | start[all.height_at + 1]) != (int)cinfo->image_height)
		return 0;

	/* A row has a whole number of intervals, or an interval is one row. */
	per_row = (cinfo->image_width + 8 * widest - 1) / (8 * widest);
	rows = (cinfo->image_height + 7) / 8;
	if (per_row % cinfo->restart_interval != 0 || rows < 2 * ROWS_PER_PART)
		return 0;
	step = per_row / cinfo->restart_interval;
	markers = rows * step - 1;

	all.height = cinfo->image_height;
	all.color_transform = state->color_transform;
	all.invert_cmyk = state->invert_cmyk;
	all.l2factor = state->l2factor;
	all.stride = (size_t)((cinfo->image_width + (1 << state->l2factor) - 1) >> state->l2factor) * cinfo->num_components;
	rows = (cinfo->image_height + (1 << state->l2factor) - 1) >> state->l2factor;
	if (all.stride * rows > LARGEST_WHOLE)
		return 0;

	fz_var(seen);
	fz_try(ctx)
	{
		int parts_len = (cinfo->image_height + 8 * ROWS_PER_PART - 1) / (8 * ROWS_PER_PART);
		all.part = fz_malloc_array(ctx, parts_len, const unsigned char *);
		all.part[0] = scan;

		/* Every marker has to be there, in its order. */
		for (p = scan; (p = memchr(p, 0xFF, end - p)) != NULL && p + 1 < end; p += 2)
		{
			if (p[1] == 0)
				continue;
			if (seen == markers || p[1] != 0xD0 + (seen & 7))
				break;
			if (++seen % (step * ROWS_PER_PART) == 0)
				all.part[seen / (step * ROWS_PER_PART)] = p + 2;
		}
		if (seen == markers && p && p + 1 < end && p[1] == JPEG_EOI)
		{
			state->whole = fz_malloc(ctx, all.stride * rows);
			all.samples = state->whole;
			dispatch_apply(parts_len, DISPATCH_APPLY_AUTO, ^(size_t i) {
				if (!failed && !decode_part(parts, (int)i))
					failed = 1;
			});
			if (failed)
			{
				fz_free(ctx, state->whole);
				state->whole = NULL;
			}
		}
	}
	fz_always(ctx)
		fz_free(ctx, all.part);
	fz_catch(ctx)
	{
		/* Not enough memory for all of it at once. */
		fz_rethrow_unless(ctx, FZ_ERROR_SYSTEM);
		fz_ignore_error(ctx);
	}
	if (!state->whole)
		return 0;
	state->rp = state->whole;
	state->wp = state->whole + all.stride * rows;
	return 1;
}
#endif

static int
next_dctd(fz_context *ctx, fz_stream *stm, size_t max)
{
	fz_dctd *state = stm->state;
	j_decompress_ptr cinfo = &state->cinfo;
	unsigned char *p = state->buffer;
	unsigned char *ep;
	int c;

	if (state->whole)
		return EOF;

	if (max > sizeof(state->buffer))
		max = sizeof(state->buffer);
	ep = state->buffer + max;

	fz_try(ctx)
	{
		if (!state->init)
		{
			const unsigned char *start;

			state->init = 1;

			/* Skip over any stray whitespace at the start of the stream */
			while ((c = fz_peek_byte(ctx, state->chain)) == '\n' || c == '\r' || c == ' ')
				(void)fz_read_byte(ctx, state->chain);

			jpeg_create_decompress(cinfo);

			cinfo->src = &state->srcmgr;
			cinfo->src->init_source = init_source_dct;
			cinfo->src->fill_input_buffer = fill_input_buffer_dct;
			cinfo->src->skip_input_data = skip_input_data_dct;
			cinfo->src->resync_to_restart = jpeg_resync_to_restart;
			cinfo->src->term_source = term_source_dct;

			/* optionally load additional JPEG tables first */
			if (state->jpegtables)
			{
				state->curr_stm = state->jpegtables;
				cinfo->src->next_input_byte = state->curr_stm->rp;
				cinfo->src->bytes_in_buffer = state->curr_stm->wp - state->curr_stm->rp;
				jpeg_read_header(cinfo, 0);
				state->curr_stm->rp = state->curr_stm->wp - state->cinfo.src->bytes_in_buffer;
				state->curr_stm = state->chain;
			}

			start = state->curr_stm->rp;
			cinfo->src->next_input_byte = start;
			cinfo->src->bytes_in_buffer = state->curr_stm->wp - state->curr_stm->rp;

			jpeg_read_header(cinfo, 1);

			if (decode_in_parts(ctx, state, start))
			{
				stm->rp = state->whole;
				stm->wp = state->wp;
				stm->pos += stm->wp - stm->rp;
				break;
			}

			set_color_and_scale(cinfo, state->color_transform, state->l2factor);
			jpeg_start_decompress(cinfo);

			state->stride = cinfo->output_width * cinfo->output_components;
			state->scanline = Memento_label(fz_malloc(ctx, state->stride), "dct_scanline");
			state->rp = state->scanline;
			state->wp = state->scanline;
		}

		p = take_scanline(state, p, ep);

		while (p < ep)
		{
			if (cinfo->output_scanline == cinfo->output_height)
				break;

			if (p + state->stride <= ep)
			{
				jpeg_read_scanlines(cinfo, &p, 1);
				if (state->invert_cmyk && cinfo->num_components == 4)
					invert_cmyk(p, state->stride);
				p += state->stride;
			}
			else
			{
				jpeg_read_scanlines(cinfo, &state->scanline, 1);
				if (state->invert_cmyk && cinfo->num_components == 4)
					invert_cmyk(state->scanline, state->stride);
				state->rp = state->scanline;
				state->wp = state->scanline + state->stride;
			}

			p = take_scanline(state, p, ep);
		}
		stm->rp = state->buffer;
		stm->wp = p;
		stm->pos += (p - state->buffer);
	}
	fz_catch(ctx)
	{
		if (cinfo->src)
			state->curr_stm->rp = state->curr_stm->wp - cinfo->src->bytes_in_buffer;
		fz_rethrow(ctx);
	}

	if (stm->rp == stm->wp)
		return EOF;

	return *stm->rp++;
}

static void
close_dctd(fz_context *ctx, void *state_)
{
	fz_dctd *state = (fz_dctd *)state_;

	if (state->init)
	{
		/* We call jpeg_abort rather than the more usual
		 * jpeg_finish_decompress here. This has the same effect,
		 * but doesn't spew warnings if we didn't read enough data etc.
		 * Annoyingly jpeg_abort can throw
		 */
		fz_try(ctx)
			jpeg_abort((j_common_ptr)&state->cinfo);
		fz_catch(ctx)
		{
			/* Ignore any errors here */
		}

		jpeg_destroy_decompress(&state->cinfo);
	}

	fz_dct_mem_term(&state->cinfo);

	if (state->cinfo.src)
		state->curr_stm->rp = state->curr_stm->wp - state->cinfo.src->bytes_in_buffer;

	fz_free(ctx, state->scanline);
	fz_free(ctx, state->whole);
	fz_drop_stream(ctx, state->chain);
	fz_drop_stream(ctx, state->jpegtables);
	fz_free(ctx, state);
}

fz_stream *
fz_open_dctd(fz_context *ctx, fz_stream *chain, int color_transform, int invert_cmyk, int l2factor, fz_stream *jpegtables)
{
	fz_dctd *state = fz_malloc_struct(ctx, fz_dctd);
	j_decompress_ptr cinfo = &state->cinfo;

	state->ctx = ctx;

	fz_try(ctx)
		fz_dct_mem_init(cinfo, state);
	fz_catch(ctx)
	{
		fz_free(ctx, state);
		fz_rethrow(ctx);
	}

	state->color_transform = color_transform;
	state->invert_cmyk = invert_cmyk;
	state->init = 0;
	state->l2factor = l2factor;
	state->chain = fz_keep_stream(ctx, chain);
	state->jpegtables = fz_keep_stream(ctx, jpegtables);
	state->curr_stm = state->chain;

	cinfo->src = NULL;
	cinfo->err = &state->errmgr;
	jpeg_std_error(cinfo->err);
	cinfo->err->output_message = output_message_dct;
	cinfo->err->error_exit = error_exit_dct;

	return fz_new_stream(ctx, state, next_dctd, close_dctd);
}
