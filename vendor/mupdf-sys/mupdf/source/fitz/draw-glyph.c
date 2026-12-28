// Copyright (C) 2004-2021 Artifex Software, Inc.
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
#include "glyph-imp.h"
#include "pixmap-imp.h"

#include <string.h>
#include <math.h>

#define MAX_GLYPH_SIZE 256
#define MAX_CACHE_SIZE (1024*1024)
/* Cove: a side of a Type 3 letter, whose size says little about its box. */
#define MAX_T3_SIDE 1024

#define GLYPH_HASH_LEN 509

typedef struct
{
	fz_font *font;
	fz_colorspace *model; /* Cove: what a Type 3 letter was colored for. */
	int a, b;
	int c, d;
	float width, miter; /* Cove: these and the last two for outlined letters. */
	unsigned short gid;
	unsigned char e, f;
	unsigned char aa;
	unsigned char stroked, cap;
	unsigned char display; /* Cove: as `model`. No gaps: a key is compared and hashed as bytes. */
} fz_glyph_key;

typedef struct fz_glyph_cache_entry
{
	fz_glyph_key key;
	unsigned hash;
	struct fz_glyph_cache_entry *lru_prev;
	struct fz_glyph_cache_entry *lru_next;
	struct fz_glyph_cache_entry *bucket_next;
	struct fz_glyph_cache_entry *bucket_prev;
	fz_glyph *val;
} fz_glyph_cache_entry;

/* Cove: the letters one thread drew last, so that drawing them again takes no
 * lock. A page is mostly the same few hundred letters, and with only the shared
 * cache its drawing threads spent nine tenths of their time queueing for it.
 * Each entry keeps its font and glyph. Type 3 glyphs stay out: a closing PDF
 * must be able to let go of theirs at once. Large glyphs stay out as well, so
 * a thread holds at most RECENT_GLYPHS * MAX_RECENT_SIZE. See
 * vendor/PATCHES.md. */
#define RECENT_GLYPHS 2048
#define MAX_RECENT_SIZE 4096

struct fz_recent_glyphs
{
	int purges;
	struct
	{
		fz_glyph_key key;
		fz_glyph *val;
	} entry[RECENT_GLYPHS];
};

struct fz_glyph_cache
{
	int refs;
	int purges;
	size_t total;
#ifndef NDEBUG
	int num_evictions;
	ptrdiff_t evicted;
#endif
	fz_glyph_cache_entry *entry[GLYPH_HASH_LEN];
	fz_glyph_cache_entry *lru_head;
	fz_glyph_cache_entry *lru_tail;
};

static size_t
fz_glyph_size(fz_context *ctx, fz_glyph *glyph)
{
	if (glyph == NULL)
		return 0;
	return sizeof(fz_glyph) + glyph->size + fz_pixmap_size(ctx, glyph->pixmap);
}

void
fz_new_glyph_cache_context(fz_context *ctx)
{
	fz_glyph_cache *cache;

	cache = fz_malloc_struct(ctx, fz_glyph_cache);
	cache->total = 0;
	cache->refs = 1;

	ctx->glyph_cache = cache;
}

static void
drop_glyph_cache_entry(fz_context *ctx, fz_glyph_cache_entry *entry)
{
	fz_glyph_cache *cache = ctx->glyph_cache;

	if (entry->lru_next)
		entry->lru_next->lru_prev = entry->lru_prev;
	else
		cache->lru_tail = entry->lru_prev;
	if (entry->lru_prev)
		entry->lru_prev->lru_next = entry->lru_next;
	else
		cache->lru_head = entry->lru_next;
	cache->total -= fz_glyph_size(ctx, entry->val);
	if (entry->bucket_next)
		entry->bucket_next->bucket_prev = entry->bucket_prev;
	if (entry->bucket_prev)
		entry->bucket_prev->bucket_next = entry->bucket_next;
	else
		cache->entry[entry->hash] = entry->bucket_next;
	fz_drop_font(ctx, entry->key.font);
	fz_drop_glyph(ctx, entry->val);
	fz_free(ctx, entry);
}

static void
forget_recent_glyphs(fz_context *ctx, fz_recent_glyphs *recent)
{
	int i;

	for (i = 0; i < RECENT_GLYPHS; i++)
	{
		if (recent->entry[i].val == NULL)
			continue;
		fz_drop_font(ctx, recent->entry[i].key.font);
		fz_drop_glyph(ctx, recent->entry[i].val);
		recent->entry[i].val = NULL;
	}
}

void
fz_drop_recent_glyphs(fz_context *ctx)
{
	if (ctx->recent_glyphs)
		forget_recent_glyphs(ctx, ctx->recent_glyphs);
	fz_free(ctx, ctx->recent_glyphs);
	ctx->recent_glyphs = NULL;
}

/* This thread's letters, or NULL without memory for them. A purge of the shared
 * cache reaches each thread the next time it draws. */
static fz_recent_glyphs *
recent_glyphs(fz_context *ctx)
{
	fz_recent_glyphs *recent = ctx->recent_glyphs;
	int purges = __atomic_load_n(&ctx->glyph_cache->purges, __ATOMIC_RELAXED);

	if (recent == NULL)
	{
		recent = ctx->recent_glyphs = fz_calloc_no_throw(ctx, 1, sizeof *recent);
		if (recent)
			recent->purges = purges;
	}
	else if (recent->purges != purges)
	{
		forget_recent_glyphs(ctx, recent);
		recent->purges = purges;
	}
	return recent;
}

static void
remember_glyph(fz_context *ctx, fz_recent_glyphs *recent, unsigned slot, const fz_glyph_key *key, fz_glyph *val)
{
	fz_font *old_font = recent->entry[slot].key.font;
	fz_glyph *old = recent->entry[slot].val;

	if (fz_glyph_size(ctx, val) > MAX_RECENT_SIZE)
		return;
	recent->entry[slot].key = *key;
	fz_keep_font(ctx, key->font);
	recent->entry[slot].val = fz_keep_glyph(ctx, val);
	if (old)
	{
		fz_drop_font(ctx, old_font);
		fz_drop_glyph(ctx, old);
	}
}

/* The glyph cache lock is always held when this function is called. */
static void
do_purge(fz_context *ctx)
{
	fz_glyph_cache *cache = ctx->glyph_cache;
	int i;

	(void)__atomic_add_fetch(&cache->purges, 1, __ATOMIC_RELAXED);

	for (i = 0; i < GLYPH_HASH_LEN; i++)
	{
		while (cache->entry[i])
			drop_glyph_cache_entry(ctx, cache->entry[i]);
	}

	cache->total = 0;
}

void
fz_purge_glyph_cache(fz_context *ctx)
{
	fz_lock(ctx, FZ_LOCK_GLYPHCACHE);
	do_purge(ctx);
	fz_unlock(ctx, FZ_LOCK_GLYPHCACHE);
}

void
fz_drop_glyph_cache_context(fz_context *ctx)
{
	if (!ctx || !ctx->glyph_cache)
		return;

	fz_lock(ctx, FZ_LOCK_GLYPHCACHE);
	ctx->glyph_cache->refs--;
	if (ctx->glyph_cache->refs == 0)
	{
		do_purge(ctx);
		fz_free(ctx, ctx->glyph_cache);
		ctx->glyph_cache = NULL;
	}
	fz_unlock(ctx, FZ_LOCK_GLYPHCACHE);
}

fz_glyph_cache *
fz_keep_glyph_cache(fz_context *ctx)
{
	fz_lock(ctx, FZ_LOCK_GLYPHCACHE);
	ctx->glyph_cache->refs++;
	fz_unlock(ctx, FZ_LOCK_GLYPHCACHE);
	return ctx->glyph_cache;
}

float
fz_subpixel_adjust(fz_context *ctx, fz_matrix *ctm, fz_matrix *subpix_ctm, unsigned char *qe, unsigned char *qf)
{
	float size = fz_matrix_expansion(*ctm);
	int q, hq, vq, qmin;
	float pix_e, pix_f, r, hr, vr, rmin;

	/* Quantise the subpixel positions. First, in the direction of
	 * movement (i.e. normally X). We never need more than 4 subpixel
	 * positions for glyphs - arguably even that is too much.
	 * Suppress this as we get larger, because it makes less impact. */
	if (size >= 48)
		q = 0, r = 0.5f;
	else if (size >= 24)
		q = 128, r = 0.25f;
	else
		q = 192, r = 0.125f;

	/* Then in the 'downward' direction (normally Y). */
	if (size >= 8)
		qmin = 0, rmin = 0.5f;
	else if (size >= 4)
		qmin = 128, rmin =  0.25f;
	else
		qmin = 192, rmin = 0.125f;

	/* Suppress subpixel antialiasing in y axis if we have a horizontal
	 * matrix, and in x axis if we have a vertical matrix, unless we're
	 * really small. */
	hq = vq = q;
	hr = vr = r;
	if (ctm->a == 0 && ctm->d == 0)
		hq = qmin, hr = rmin;
	if (ctm->b == 0 && ctm->c == 0)
		vq = qmin, vr = rmin;

	/* Split translation into pixel and subpixel parts */
	subpix_ctm->a = ctm->a;
	subpix_ctm->b = ctm->b;
	subpix_ctm->c = ctm->c;
	subpix_ctm->d = ctm->d;
	subpix_ctm->e = ctm->e + hr;
	pix_e = floorf(subpix_ctm->e);
	subpix_ctm->e -= pix_e;
	subpix_ctm->f = ctm->f + vr;
	pix_f = floorf(subpix_ctm->f);
	subpix_ctm->f -= pix_f;

	/* Quantise the subpixel part */
	*qe = (int)(subpix_ctm->e * 256) & hq;
	subpix_ctm->e = *qe / 256.0f;
	*qf = (int)(subpix_ctm->f * 256) & vq;
	subpix_ctm->f = *qf / 256.0f;

	/* Reassemble the complete translation */
	ctm->e = subpix_ctm->e + pix_e;
	ctm->f = subpix_ctm->f + pix_f;

	return size;
}

/* Cove: eight bytes at a time, for every letter drawn. */
static unsigned do_hash(const fz_glyph_key *key)
{
	uint64_t word, val = 0;
	size_t i;
	for (i = 0; i + sizeof word <= sizeof *key; i += sizeof word)
	{
		memcpy(&word, (const unsigned char *)key + i, sizeof word);
		val = (val ^ word) * 0x9E3779B97F4A7C15u;
		val ^= val >> 32;
	}
	return (unsigned)val;
}

static inline void
move_to_front(fz_glyph_cache *cache, fz_glyph_cache_entry *entry)
{
	if (entry->lru_prev == NULL)
		return; /* At front already */

	/* Unlink */
	entry->lru_prev->lru_next = entry->lru_next;
	if (entry->lru_next)
		entry->lru_next->lru_prev = entry->lru_prev;
	else
		cache->lru_tail = entry->lru_prev;
	/* Relink */
	entry->lru_next = cache->lru_head;
	if (entry->lru_next)
		entry->lru_next->lru_prev = entry;
	cache->lru_head = entry;
	entry->lru_prev = NULL;
}

/* The glyph cache lock is always held when this function is called. */
static fz_glyph *
find_in_cache(fz_context *ctx, const fz_glyph_key *key, unsigned hash)
{
	fz_glyph_cache_entry *entry = ctx->glyph_cache->entry[hash % GLYPH_HASH_LEN];

	while (entry && memcmp(&entry->key, key, sizeof *key) != 0)
		entry = entry->bucket_next;
	if (entry == NULL)
		return NULL;
	move_to_front(ctx->glyph_cache, entry);
	return fz_keep_glyph(ctx, entry->val);
}

/* A letter that was drawn before, or NULL. */
static fz_glyph *
find_glyph(fz_context *ctx, fz_recent_glyphs *recent, const fz_glyph_key *key, unsigned hash)
{
	unsigned slot = hash % RECENT_GLYPHS;
	fz_glyph *val;

	if (recent && recent->entry[slot].val && memcmp(&recent->entry[slot].key, key, sizeof *key) == 0)
		return fz_keep_glyph(ctx, recent->entry[slot].val);

	fz_lock(ctx, FZ_LOCK_GLYPHCACHE);
	val = find_in_cache(ctx, key, hash);
	fz_unlock(ctx, FZ_LOCK_GLYPHCACHE);
	if (recent && val)
		remember_glyph(ctx, recent, slot, key, val);
	return val;
}

/* Keep a new letter. Cove: letters are drawn without the cache's lock, so
 * another thread may have drawn the same one; then this gives back that one. */
static fz_glyph *
keep_new_glyph(fz_context *ctx, fz_recent_glyphs *recent, const fz_glyph_key *key, unsigned hash, fz_glyph *val)
{
	fz_glyph_cache *cache = ctx->glyph_cache;
	fz_glyph_cache_entry *entry;
	fz_glyph *earlier;

	if (val == NULL || val->w >= MAX_GLYPH_SIZE || val->h >= MAX_GLYPH_SIZE)
		return val;
	/* Without memory for the entry the letter is just not kept. */
	entry = fz_calloc_no_throw(ctx, 1, sizeof *entry);
	if (entry == NULL)
		return val;

	fz_lock(ctx, FZ_LOCK_GLYPHCACHE);
	earlier = find_in_cache(ctx, key, hash);
	if (earlier == NULL)
	{
		entry->key = *key;
		entry->hash = hash % GLYPH_HASH_LEN;
		entry->bucket_next = cache->entry[entry->hash];
		if (entry->bucket_next)
			entry->bucket_next->bucket_prev = entry;
		cache->entry[entry->hash] = entry;
		entry->val = fz_keep_glyph(ctx, val);
		fz_keep_font(ctx, key->font);

		entry->lru_next = cache->lru_head;
		if (entry->lru_next)
			entry->lru_next->lru_prev = entry;
		else
			cache->lru_tail = entry;
		cache->lru_head = entry;

		cache->total += fz_glyph_size(ctx, val);
		while (cache->total > MAX_CACHE_SIZE)
		{
#ifndef NDEBUG
			cache->num_evictions++;
			cache->evicted += fz_glyph_size(ctx, cache->lru_tail->val);
#endif
			drop_glyph_cache_entry(ctx, cache->lru_tail);
		}
	}
	fz_unlock(ctx, FZ_LOCK_GLYPHCACHE);

	if (earlier)
	{
		fz_free(ctx, entry);
		fz_drop_glyph(ctx, val);
		val = earlier;
	}
	if (recent)
		remember_glyph(ctx, recent, hash % RECENT_GLYPHS, key, val);
	return val;
}

static void
fill_key(fz_glyph_key *key, fz_font *font, int gid, fz_matrix subpix_ctm, int aa)
{
	key->font = font;
	key->gid = gid;
	key->a = subpix_ctm.a * 65536;
	key->b = subpix_ctm.b * 65536;
	key->c = subpix_ctm.c * 65536;
	key->d = subpix_ctm.d * 65536;
	key->aa = aa;
}

fz_glyph *
fz_render_stroked_glyph(fz_context *ctx, fz_font *font, int gid, fz_matrix *trm, fz_matrix ctm, fz_colorspace *model, const fz_stroke_state *stroke, const fz_irect *scissor, int aa)
{
	fz_glyph_key key;
	fz_matrix subpix_trm;
	fz_recent_glyphs *recent;
	fz_glyph *val;
	unsigned hash;
	float size;

	if (!fz_font_ft_face(ctx, font))
		return fz_render_glyph(ctx, font, gid, trm, model, scissor, 1, aa);
	if (stroke->dash_len > 0)
		return NULL;

	memset(&key, 0, sizeof key);
	size = fz_subpixel_adjust(ctx, trm, &subpix_trm, &key.e, &key.f);
	if (size > MAX_GLYPH_SIZE)
		return fz_render_ft_stroked_glyph(ctx, font, gid, subpix_trm, ctm, stroke, aa);

	/* Cove: outlined letters are kept as well. The key has all that
	 * fz_render_ft_stroked_glyph reads. */
	fill_key(&key, font, gid, subpix_trm, aa);
	key.width = stroke->linewidth * fz_matrix_expansion(ctm);
	key.miter = stroke->miterlimit;
	key.stroked = 1 + stroke->linejoin;
	key.cap = stroke->start_cap;

	hash = do_hash(&key);
	recent = recent_glyphs(ctx);
	val = find_glyph(ctx, recent, &key, hash);
	if (val)
		return val;
	val = fz_render_ft_stroked_glyph(ctx, font, gid, subpix_trm, ctm, stroke, aa);
	return keep_new_glyph(ctx, recent, &key, hash, val);
}

/* Only the visible part of such a letter is drawn, and not kept. */
static int
large_t3_glyph(fz_context *ctx, fz_font *font, int gid, fz_matrix ctm)
{
	fz_rect box = fz_bound_glyph(ctx, font, gid, ctm);
	return box.x1 - box.x0 > MAX_T3_SIDE || box.y1 - box.y0 > MAX_T3_SIDE;
}

fz_glyph *
fz_render_glyph(fz_context *ctx, fz_font *font, int gid, fz_matrix *ctm, fz_colorspace *model, const fz_irect *scissor, int alpha, int aa)
{
	fz_glyph_key key;
	fz_matrix subpix_ctm;
	fz_irect subpix_scissor;
	float size;
	fz_glyph *val;
	fz_recent_glyphs *recent = NULL;
	unsigned hash;
	int is_ft_font = !!fz_font_ft_face(ctx, font);

	memset(&key, 0, sizeof key);
	size = fz_subpixel_adjust(ctx, ctm, &subpix_ctm, &key.e, &key.f);
	if (size > MAX_GLYPH_SIZE)
	{
		if (is_ft_font)
			return NULL;
		subpix_scissor.x0 = scissor->x0 - floorf(ctm->e);
		subpix_scissor.y0 = scissor->y0 - floorf(ctm->f);
		subpix_scissor.x1 = scissor->x1 - floorf(ctm->e);
		subpix_scissor.y1 = scissor->y1 - floorf(ctm->f);
		if (font && font->t3lists)
			return fz_render_t3_glyph(ctx, font, gid, subpix_ctm, model, &subpix_scissor, aa);
	}

	fill_key(&key, font, gid, subpix_ctm, aa);
	/* A colored letter keeps its color space, so this pointer stays its own. */
	key.model = is_ft_font ? NULL : model;
	key.display = !is_ft_font && ctx->cove_display;
	hash = do_hash(&key);
	if (is_ft_font)
		recent = recent_glyphs(ctx);
	val = find_glyph(ctx, recent, &key, hash);
	if (val)
		return val;

	if (is_ft_font)
		val = fz_render_ft_glyph(ctx, font, gid, subpix_ctm, aa);
	/* A detached display list still owns the prepared glyphs.
	 * The PDF may already have released its Type 3 source programs. */
	else if (font && font->t3lists)
	{
		if (large_t3_glyph(ctx, font, gid, subpix_ctm))
		{
			subpix_scissor = fz_translate_irect(*scissor, -floorf(ctm->e), -floorf(ctm->f));
			return fz_render_t3_glyph(ctx, font, gid, subpix_ctm, model, &subpix_scissor, aa);
		}
		val = fz_render_t3_glyph(ctx, font, gid, subpix_ctm, model, &fz_infinite_irect, aa);
	}
	else
		fz_warn(ctx, "assert: uninitialized font structure");
	return keep_new_glyph(ctx, recent, &key, hash, val);
}

fz_pixmap *
fz_render_glyph_pixmap(fz_context *ctx, fz_font *font, int gid, fz_matrix *ctm, const fz_irect *scissor, int aa)
{
	fz_pixmap *val = NULL;
	unsigned char qe, qf;
	fz_matrix subpix_ctm;
	float size = fz_subpixel_adjust(ctx, ctm, &subpix_ctm, &qe, &qf);
	int is_ft_font = !!fz_font_ft_face(ctx, font);

	if (size <= MAX_GLYPH_SIZE)
	{
		scissor = &fz_infinite_irect;
	}
	else
	{
		if (is_ft_font)
			return NULL;
	}

	if (is_ft_font)
	{
		val = fz_render_ft_glyph_pixmap(ctx, font, gid, subpix_ctm, aa);
	}
	else if (font && font->t3lists)
	{
		val = fz_render_t3_glyph_pixmap(ctx, font, gid, subpix_ctm, NULL, scissor, aa);
	}
	else
	{
		fz_warn(ctx, "assert: uninitialized font structure");
		val = NULL;
	}

	return val;
}

void
fz_dump_glyph_cache_stats(fz_context *ctx, fz_output *out)
{
	fz_glyph_cache *cache = ctx->glyph_cache;
	fz_write_printf(ctx, out, "Glyph Cache Size: %zu\n", cache->total);
#ifndef NDEBUG
	fz_write_printf(ctx, out, "Glyph Cache Evictions: %d (%zu bytes)\n", cache->num_evictions, cache->evicted);
#endif
}
