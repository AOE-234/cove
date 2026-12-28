// Copyright (C) 2004-2024 Artifex Software, Inc.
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

#ifndef FITZ_PIXMAP_IMP_H
#define FITZ_PIXMAP_IMP_H

void fz_drop_pixmap_imp(fz_context *ctx, fz_storable *pix);

void fz_premultiply_pixmap(fz_context *ctx, fz_pixmap *pix);

typedef struct fz_scale_cache fz_scale_cache;

fz_scale_cache *fz_new_scale_cache(fz_context *ctx);
void fz_drop_scale_cache(fz_context *ctx, fz_scale_cache *cache);
/* The same without a clip for a whole picture of w x h, of which only some rows are worked out. */
fz_pixmap *fz_scale_pixmap_rows(fz_context *ctx, const fz_pixmap *src, int w, int h, int row0, int row1, fz_scale_cache *cache_x, fz_scale_cache *cache_y);
fz_pixmap *fz_scale_pixmap_cached(fz_context *ctx, const fz_pixmap *src, float x, float y, float w, float h, const fz_irect *clip, fz_scale_cache *cache_x, fz_scale_cache *cache_y);

void fz_subsample_pixblock(unsigned char *s, int w, int h, int n, int factor, ptrdiff_t stride);

fz_irect fz_pixmap_bbox_no_ctx(const fz_pixmap *src);

void fz_decode_indexed_tile(fz_context *ctx, fz_pixmap *pix, const float *decode, int maxval);
void fz_unpack_tile(fz_context *ctx, fz_pixmap *dst, unsigned char *src, int n, int depth, size_t stride, int scale);

fz_pixmap *fz_new_pixmap_from_8bpp_data(fz_context *ctx, int x, int y, int w, int h, unsigned char *sp, int span);
fz_pixmap *fz_new_pixmap_from_1bpp_data(fz_context *ctx, int x, int y, int w, int h, unsigned char *sp, int span);
fz_pixmap *fz_new_pixmap_from_float_data(fz_context *ctx, fz_colorspace *cs, int w, int h, float *sp);

#define fz_valgrind_pixmap(pix) do {} while (0)

/*
	Convert a region of the src pixmap into the dst pixmap
	via an optional proofing colorspace, prf.

	We assume that we never map from a DeviceN space to another
	DeviceN space here.
 */
fz_pixmap *fz_copy_pixmap_area_converting_seps(fz_context *ctx, fz_pixmap *src, fz_pixmap *dst, fz_colorspace *prf, fz_color_params color_params, fz_default_colorspaces *default_cs);

/*
	Cove: the colors a conversion worked out last, for inputs of one to
	four bytes. Each input has one place in the table, and the whole
	input is compared, so a hit is always the right color. With one byte
	every input has its own place.
*/
typedef struct
{
	uint64_t *keys; /* the input plus one; 0 is an empty place */
	unsigned char *colors;
	int in, out, shift;
} fz_color_memo;

/* Returns 0, and changes nothing, when there is no memory for the table. */
static inline int
fz_new_color_memo(fz_context *ctx, fz_color_memo *memo, int in, int out, size_t pixels)
{
	int bits = 8;
	if (in > 1)
		while (bits < 16 && ((size_t)4 << bits) < pixels)
			bits++;
	memo->keys = fz_calloc_no_throw(ctx, (size_t)1 << bits, sizeof(uint64_t) + out);
	if (!memo->keys)
		return 0;
	memo->colors = (unsigned char *)(memo->keys + ((size_t)1 << bits));
	memo->in = in;
	memo->out = out;
	memo->shift = 32 - bits;
	return 1;
}

static inline void
fz_drop_color_memo(fz_context *ctx, fz_color_memo *memo)
{
	fz_free(ctx, memo->keys);
	memo->keys = NULL;
}

static inline uint32_t
fz_color_memo_input(const fz_color_memo *memo, const unsigned char *in)
{
	switch (memo->in)
	{
	case 1: return in[0];
	case 2: return in[0] | in[1] << 8;
	case 3: return in[0] | in[1] << 8 | in[2] << 16;
	default: return in[0] | in[1] << 8 | in[2] << 16 | (uint32_t)in[3] << 24;
	}
}

static inline uint32_t
fz_color_memo_place(const fz_color_memo *memo, uint32_t input)
{
	return memo->in == 1 ? input : (input * 0x9E3779B1u) >> memo->shift;
}

/* Points color at the place for this input. True if the color is there;
 * otherwise write it there, then keep it. */
static inline int
fz_find_color_memo(const fz_color_memo *memo, const unsigned char *in, unsigned char **color)
{
	uint32_t input = fz_color_memo_input(memo, in);
	uint32_t place = fz_color_memo_place(memo, input);
	*color = memo->colors + place * (size_t)memo->out;
	return memo->keys[place] == (uint64_t)input + 1;
}

static inline void
fz_keep_color_memo(fz_color_memo *memo, const unsigned char *in)
{
	uint32_t input = fz_color_memo_input(memo, in);
	memo->keys[fz_color_memo_place(memo, input)] = (uint64_t)input + 1;
}

#endif
