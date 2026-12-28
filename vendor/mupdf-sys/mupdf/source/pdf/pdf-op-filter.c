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
#include "mupdf/pdf.h"

#include "pdf-imp.h"

#include <string.h>

typedef enum
{
	FLUSH_CTM = 1,
	FLUSH_COLOR_F = 2,
	FLUSH_COLOR_S = 4,
	FLUSH_TEXT = 8,
	FLUSH_OP = 16,
	FLUSH_TEXT_STATE = 32, /* Cove: with FLUSH_TEXT, also outside of BT and ET */

	FLUSH_ALL = 15,
	FLUSH_NO_COLOR = 1+8, /* Cove: for what draws in no color or its own */
	FLUSH_STROKE = 1+4,
	FLUSH_FILL = 1+2
} gstate_flush_flags;

typedef struct pdf_filter_gstate_sc
{
	char name[256];
	char shown[256]; /* Cove: name, or that of a redacted copy */
	pdf_pattern *pat;
	fz_shade *shd;
	int n;
	float c[FZ_MAX_COLORS];
} pdf_filter_gstate_sc;

typedef struct pdf_filter_gstate
{
	fz_matrix ctm;
	struct
	{
		char name[256];
		fz_colorspace *cs;
	} cs, CS;
	pdf_filter_gstate_sc sc, SC;
	struct
	{
		fz_linecap linecap;
		fz_linejoin linejoin;
		float linewidth;
		float miterlimit;
	} stroke;
	pdf_text_state text;
} pdf_filter_gstate;

typedef enum
{
	NO_CLIP_OP,
	CLIP_W,
	CLIP_Wstar
} clip_op_t;

typedef struct filter_gstate
{
	struct filter_gstate *next;
	struct pdf_sanitize_processor *font_from; /* the list that names the font */
	int pushed;
	fz_rect clip_rect;
	pdf_filter_gstate pending;
	pdf_filter_gstate sent;
	clip_op_t clip_op;
	int clip_removed; /* clip_rect is empty because its shape was removed */
	/* Opacity values are not queued, so don't go into pending/sent.
	 * We only track these for invisible text removal. */
	float ca;
	float CA;
} filter_gstate;

typedef struct
{
	char *utf8;
	int edited;
	int pos;
} editable_str;

typedef struct tag_record
{
	int bdc;
	char *tag;
	pdf_obj *raw;
	pdf_obj *cooked;

	int mcid_num;
	pdf_obj *mcid_obj;
	editable_str alt;
	editable_str actualtext;

	struct tag_record *prev;
} tag_record;

typedef struct pdf_sanitize_processor
{
	pdf_processor super;
	pdf_document *doc;
	int structparents;
	pdf_obj *structarray;
	filter_gstate *gstate;
	int own_q; /* Cove: how many q of the content are open */
	pdf_text_object_state tos;
	/* If Td_pending, then any Tm_pending can be ignored and we can just
	 * send a Td with Td_value rather than the Tm. */
	int Td_pending;
	fz_point Td_value;
	int Tm_pending;
	int BT_pending;
	int in_BT;
	float Tm_adjust; /* Cove: the gap to leave, as a distance */
	tag_record *current_tags;
	tag_record *pending_tags;
	pdf_resource_stack *new_rstack;
	pdf_obj *image_calls; /* source and generated names for each Do */
	pdf_obj *mask_calls; /* the same for each gs that sets a soft mask group */
	int last_name; /* Cove: the number in the last name made up */
	pdf_cycle_list *form_ancestors;
	pdf_sanitize_filter_options *options;
	fz_matrix transform;
	/* Has any marking text been sent so far this text object? */
	int text_sent;
	/* Has any marking text been removed so far this text object? */
	int text_removed;
	pdf_filter_options *global_options;
	fz_path *path;
	fz_hash_table *letters; /* those keep_letter_resources has read */
	fz_rect painted; /* Cove: what the next color sent fills, on the page */
	fz_hash_table *copies; /* the names of those a redaction made, by copy_key */
} pdf_sanitize_processor;

static void
copy_resource(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *key, const char *name)
{
	pdf_obj *res, *obj;

	if (!name || name[0] == 0)
		return;

	/* Cove: it may be the copy of keep_letter_resources. */
	if (key == PDF_NAME(Font) && pdf_dict_gets(ctx, pdf_dict_get(ctx, p->new_rstack->resources, key), name))
		return;

	obj = pdf_lookup_resource(ctx, p->super.rstack, key, name);
	if (obj)
	{
		res = pdf_dict_get(ctx, p->new_rstack->resources, key);
		if (!res)
		{
			res = pdf_new_dict(ctx, pdf_get_bound_document(ctx, p->new_rstack->resources), 1);
			pdf_dict_put_drop(ctx, p->new_rstack->resources, key, res);
		}
		pdf_dict_puts(ctx, res, name, obj);
	}
}

/* Cove: only once text is sent in it, so that a font whose letters are all
 * removed goes with them. */
static void
copy_font(fz_context *ctx, pdf_sanitize_processor *p)
{
	fz_string *name = p->gstate->pending.text.fontname;

	if (name && p->gstate->font_from == p)
		copy_resource(ctx, p, PDF_NAME(Font), fz_cstring_from_string(name));
}

static void
add_resource(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *key, const char *name, pdf_obj *val)
{
	pdf_obj *res = pdf_dict_get(ctx, p->new_rstack->resources, key);
	if (!res)
		res = pdf_dict_put_dict(ctx, p->new_rstack->resources, key, 8);
	pdf_dict_puts(ctx, res, name, val);
}

static pdf_obj *
kind_named_by(const char *op)
{
	if (!strcmp(op, "Tf")) return PDF_NAME(Font);
	if (!strcmp(op, "Do")) return PDF_NAME(XObject);
	if (!strcmp(op, "gs")) return PDF_NAME(ExtGState);
	if (!strcmp(op, "sh")) return PDF_NAME(Shading);
	if (!strcmp(op, "cs") || !strcmp(op, "CS")) return PDF_NAME(ColorSpace);
	if (!strcmp(op, "scn") || !strcmp(op, "SCN")) return PDF_NAME(Pattern);
	if (!strcmp(op, "BDC") || !strcmp(op, "DP")) return PDF_NAME(Properties);
	return NULL;
}

static void
keep_for_letter(fz_context *ctx, pdf_sanitize_processor *p, const char *fontname, pdf_obj *key, const char *name)
{
	pdf_obj *obj = pdf_lookup_resource(ctx, p->super.rstack, key, name);
	pdf_obj *fonts = pdf_dict_get(ctx, p->new_rstack->resources, PDF_NAME(Font));
	pdf_obj *font = pdf_dict_gets(ctx, fonts, fontname);
	pdf_obj *list, *part;

	if (!obj || !font)
		return;
	list = pdf_dict_get(ctx, font, PDF_NAME(Resources));
	if (!list)
	{
		font = pdf_add_object_drop(ctx, p->doc, pdf_copy_dict(ctx, font));
		pdf_dict_puts_drop(ctx, fonts, fontname, font);
		list = pdf_dict_put_dict(ctx, font, PDF_NAME(Resources), 1);
	}
	part = pdf_dict_get(ctx, list, key);
	if (!part)
		part = pdf_dict_put_dict(ctx, list, key, 1);
	pdf_dict_puts(ctx, part, name, obj);
}

/* Cove: letters that are drawings can take what they name from the list around
 * the text. The new one has only what the text itself names, so their font gets
 * a copy with a list of its own, for the letters that stay. */
static void
keep_letter_resources(fz_context *ctx, pdf_sanitize_processor *p)
{
	filter_gstate *gstate = p->gstate;
	pdf_text_state *text = &gstate->pending.text;
	const char *fontname = text->fontname ? text->fontname->str : NULL;
	fz_font *shown = text->font->font;
	int gid = p->tos.gid;
	struct { pdf_obj *font; size_t gid; } key;
	char name[256] = "";
	int names_space = 0, c = 0, before, last;
	fz_stream *stm = NULL;
	pdf_lexbuf lex;
	pdf_token tok;

	/* A form can show letters in the font of its caller. */
	if (gstate->font_from)
		p = gstate->font_from;
	if (!shown->t3procs || gid < 0 || gid > 255 || !shown->t3procs[gid] || !fontname || p->image_calls)
		return;
	copy_font(ctx, p);
	key.font = pdf_lookup_resource(ctx, p->super.rstack, PDF_NAME(Font), fontname);
	key.gid = gid;
	if (!key.font || pdf_dict_get(ctx, key.font, PDF_NAME(Resources)))
		return;
	if (!p->letters)
		p->letters = fz_new_hash_table(ctx, 64, sizeof key, -1, NULL);
	if (fz_hash_find(ctx, p->letters, &key))
		return;
	fz_hash_insert(ctx, p->letters, &key, key.font);

	fz_var(stm);
	pdf_lexbuf_init(ctx, &lex, PDF_LEXBUF_SMALL);
	fz_try(ctx)
	{
		stm = fz_open_buffer(ctx, shown->t3procs[gid]);
		while ((tok = pdf_lex(ctx, stm, &lex)) != PDF_TOK_EOF)
		{
			if (tok == PDF_TOK_NAME)
			{
				if (names_space)
					keep_for_letter(ctx, p, fontname, PDF_NAME(ColorSpace), lex.scratch);
				names_space = !strcmp(lex.scratch, "CS") || !strcmp(lex.scratch, "ColorSpace");
				fz_strlcpy(name, lex.scratch, sizeof name);
			}
			else if (tok == PDF_TOK_KEYWORD)
			{
				pdf_obj *kind = kind_named_by(lex.scratch);
				if (kind && name[0])
					keep_for_letter(ctx, p, fontname, kind, name);
				/* The dots of an inline picture are no words. */
				if (!strcmp(lex.scratch, "ID"))
					for (before = last = 0; c != EOF && !(before <= ' ' && last == 'E' && c == 'I'); )
						before = last, last = c, c = fz_read_byte(ctx, stm);
				c = names_space = name[0] = 0;
			}
			else
				names_space = 0;
		}
	}
	fz_always(ctx)
	{
		fz_drop_stream(ctx, stm);
		pdf_lexbuf_fin(ctx, &lex);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
}

static void
create_resource_name(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *key, const char *prefix, char *buf, int len)
{
	pdf_obj *res = pdf_dict_get(ctx, p->new_rstack->resources, key);
	if (!res)
		res = pdf_dict_put_dict(ctx, p->new_rstack->resources, key, 8);
	/* Cove: goes on from the last name, as a page can use a form many times. */
	do
		fz_snprintf(buf, len, "%s%d", prefix, ++p->last_name);
	while (pdf_dict_gets(ctx, res, buf));
}

static void
filter_push(fz_context *ctx, pdf_sanitize_processor *p)
{
	filter_gstate *gstate = p->gstate;
	filter_gstate *new_gstate = fz_malloc_struct(ctx, filter_gstate);
	*new_gstate = *gstate;
	new_gstate->pushed = 0;
	new_gstate->next = gstate;
	p->gstate = new_gstate;

	pdf_keep_font(ctx, new_gstate->pending.text.font);
	fz_keep_string(ctx, new_gstate->pending.text.fontname);
	pdf_keep_font(ctx, new_gstate->sent.text.font);
	fz_keep_string(ctx, new_gstate->sent.text.fontname);
}

static int
filter_pop(fz_context *ctx, pdf_sanitize_processor *p)
{
	filter_gstate *gstate = p->gstate;
	filter_gstate *old = gstate->next;

	/* We are at the top, so nothing to pop! */
	if (old == NULL)
		return 1;

	if (gstate->pushed)
		if (p->super.chain->op_Q)
			p->super.chain->op_Q(ctx, p->super.chain);

	pdf_drop_font(ctx, gstate->pending.text.font);
	fz_drop_string(ctx, gstate->pending.text.fontname);
	pdf_drop_font(ctx, gstate->sent.text.font);
	fz_drop_string(ctx, gstate->sent.text.fontname);
	fz_free(ctx, gstate);
	p->gstate = old;
	return 0;
}

static void flush_tags(fz_context *ctx, pdf_sanitize_processor *p)
{
	tag_record *tag, *oldest = NULL;

	/* Cove: the oldest goes first. This turns the list round rather than calling
	 * itself for each tag, as a page can open any number of them. */
	while ((tag = p->pending_tags) != NULL)
	{
		p->pending_tags = tag->prev;
		tag->prev = oldest;
		oldest = tag;
	}
	p->pending_tags = oldest;
	while ((tag = p->pending_tags) != NULL)
	{
		if (tag->bdc)
		{
			if (p->super.chain->op_BDC)
				p->super.chain->op_BDC(ctx, p->super.chain, tag->tag, tag->raw, tag->cooked);
		}
		else if (p->super.chain->op_BMC)
			p->super.chain->op_BMC(ctx, p->super.chain, tag->tag);
		p->pending_tags = tag->prev;
		tag->prev = p->current_tags;
		p->current_tags = tag;
	}
}

static filter_gstate *
ensure_pushed(fz_context *ctx, pdf_sanitize_processor *p)
{
	filter_gstate *gstate = p->gstate;

	if (gstate->next)
	{
		/* We are not the top gstate. */
		if (p->gstate->pushed == 0)
		{
			p->gstate->pushed = 1;
			if (p->super.chain->op_q)
				p->super.chain->op_q(ctx, p->super.chain);
		}

		return gstate;
	}

	/* So gstate is the top one. We want at least one pushed. */
	filter_push(ctx, p);
	p->gstate->pushed = 1;
	if (p->super.chain->op_q)
		p->super.chain->op_q(ctx, p->super.chain);

	/* Now, gstate->pending has all been copied onto new_gstate->pending.
	 * So put, gstate->pending back to sanity. */
	pdf_drop_font(ctx, gstate->pending.text.font);
	fz_drop_string(ctx, gstate->pending.text.fontname);
	gstate->pending = p->gstate->next->sent;
	pdf_keep_font(ctx, gstate->pending.text.font);
	fz_keep_string(ctx, gstate->pending.text.fontname);

	return p->gstate;
}

static void
text_state_is_sent(fz_context *ctx, filter_gstate *gstate)
{
	pdf_drop_font(ctx, gstate->sent.text.font);
	fz_drop_string(ctx, gstate->sent.text.fontname);
	gstate->sent.text = gstate->pending.text;
	gstate->sent.text.font = pdf_keep_font(ctx, gstate->pending.text.font);
	gstate->sent.text.fontname = fz_keep_string(ctx, gstate->pending.text.fontname);
}

static const char *pattern_to_send(fz_context *ctx, pdf_sanitize_processor *p, const pdf_filter_gstate_sc *pending, const pdf_filter_gstate_sc *sent);

static void filter_flush(fz_context *ctx, pdf_sanitize_processor *p, int flush)
{
	filter_gstate *gstate = p->gstate;
	int i, new_cs;

	/* No point in sending anything if we're clipping it away! */
	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	if (flush)
		flush_tags(ctx, p);

	if (flush & FLUSH_OP)
		gstate = ensure_pushed(ctx, p);

	if (flush & FLUSH_CTM)
	{
		if (gstate->pending.ctm.a != 1 || gstate->pending.ctm.b != 0 ||
			gstate->pending.ctm.c != 0 || gstate->pending.ctm.d != 1 ||
			gstate->pending.ctm.e != 0 || gstate->pending.ctm.f != 0)
		{
			fz_matrix current = gstate->sent.ctm;

			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_cm)
				p->super.chain->op_cm(ctx, p->super.chain,
					gstate->pending.ctm.a,
					gstate->pending.ctm.b,
					gstate->pending.ctm.c,
					gstate->pending.ctm.d,
					gstate->pending.ctm.e,
					gstate->pending.ctm.f);

			gstate->sent.ctm = fz_concat(gstate->pending.ctm, current);
			gstate->pending.ctm.a = 1;
			gstate->pending.ctm.b = 0;
			gstate->pending.ctm.c = 0;
			gstate->pending.ctm.d = 1;
			gstate->pending.ctm.e = 0;
			gstate->pending.ctm.f = 0;
		}
	}

	if (flush & FLUSH_COLOR_F)
	{
		if (gstate->pending.cs.cs == fz_device_gray(ctx) && !gstate->pending.sc.pat && !gstate->pending.sc.shd && gstate->pending.sc.n == 1 &&
			(gstate->sent.cs.cs != fz_device_gray(ctx) || gstate->sent.sc.pat || gstate->sent.sc.shd || gstate->sent.sc.n != 1 || gstate->pending.sc.c[0] != gstate->sent.sc.c[0]))
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_g)
				p->super.chain->op_g(ctx, p->super.chain, gstate->pending.sc.c[0]);
			goto done_sc;
		}
		if (gstate->pending.cs.cs == fz_device_rgb(ctx) && !gstate->pending.sc.pat && !gstate->pending.sc.shd && gstate->pending.sc.n == 3 &&
			(gstate->sent.cs.cs != fz_device_rgb(ctx) || gstate->sent.sc.pat || gstate->sent.sc.shd || gstate->sent.sc.n != 3 || gstate->pending.sc.c[0] != gstate->sent.sc.c[0] ||
				gstate->pending.sc.c[1] != gstate->sent.sc.c[1] || gstate->pending.sc.c[2] != gstate->sent.sc.c[2]))
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_rg)
				p->super.chain->op_rg(ctx, p->super.chain, gstate->pending.sc.c[0], gstate->pending.sc.c[1], gstate->pending.sc.c[2]);
			goto done_sc;
		}
		if (gstate->pending.cs.cs == fz_device_cmyk(ctx) && !gstate->pending.sc.pat && !gstate->pending.sc.shd && gstate->pending.sc.n == 4 &&
			(gstate->sent.cs.cs != fz_device_cmyk(ctx) || gstate->sent.sc.pat || gstate->sent.sc.shd || gstate->sent.sc.n != 4 || gstate->pending.sc.c[0] != gstate->sent.sc.c[0] ||
				gstate->pending.sc.c[1] != gstate->sent.sc.c[1] || gstate->pending.sc.c[2] != gstate->sent.sc.c[2] || gstate->pending.sc.c[3] != gstate->sent.sc.c[3]))
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_k)
				p->super.chain->op_k(ctx, p->super.chain, gstate->pending.sc.c[0], gstate->pending.sc.c[1], gstate->pending.sc.c[2], gstate->pending.sc.c[3]);
			goto done_sc;
		}

		/* Cove: a new color space starts at a color of its own, so equal
		 * numbers have to be sent again. */
		new_cs = strcmp(gstate->pending.cs.name, gstate->sent.cs.name);
		if (new_cs)
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_cs)
				p->super.chain->op_cs(ctx, p->super.chain, gstate->pending.cs.name, gstate->pending.cs.cs);
		}

		/* pattern or shading */
		if (gstate->pending.sc.name[0])
		{
			const char *name = pattern_to_send(ctx, p, &gstate->pending.sc, &gstate->sent.sc);
			int emit = new_cs;
			if (strcmp(name, gstate->sent.sc.shown))
				emit = 1;
			if (gstate->pending.sc.n != gstate->sent.sc.n)
				emit = 1;
			else
				for (i = 0; i < gstate->pending.sc.n; ++i)
					if (gstate->pending.sc.c[i] != gstate->sent.sc.c[i])
						emit = 1;
			if (emit)
			{
				gstate = ensure_pushed(ctx, p);
				if (!strcmp(name, gstate->pending.sc.name))
					copy_resource(ctx, p, PDF_NAME(Pattern), name);
				if (gstate->pending.sc.pat)
					if (p->super.chain->op_sc_pattern)
						p->super.chain->op_sc_pattern(ctx, p->super.chain, name, gstate->pending.sc.pat, gstate->pending.sc.n, gstate->pending.sc.c);
				if (gstate->pending.sc.shd)
					if (p->super.chain->op_sc_shade)
						p->super.chain->op_sc_shade(ctx, p->super.chain, name, gstate->pending.sc.shd);
			}
			fz_strlcpy(gstate->pending.sc.shown, name, sizeof gstate->pending.sc.shown);
		}

		/* plain color */
		else
		{
			int emit = new_cs;
			if (gstate->pending.sc.n != gstate->sent.sc.n)
				emit = 1;
			else
				for (i = 0; i < gstate->pending.sc.n; ++i)
					if (gstate->pending.sc.c[i] != gstate->sent.sc.c[i])
						emit = 1;
			if (emit && gstate->pending.sc.n > 0)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_sc_color)
					p->super.chain->op_sc_color(ctx, p->super.chain, gstate->pending.sc.n, gstate->pending.sc.c);
			}
		}

done_sc:
		gstate->sent.cs = gstate->pending.cs;
		gstate->sent.sc = gstate->pending.sc;
	}

	if (flush & FLUSH_COLOR_S)
	{
		if (gstate->pending.CS.cs == fz_device_gray(ctx) && !gstate->pending.SC.pat && !gstate->pending.SC.shd && gstate->pending.SC.n == 1 &&
			(gstate->sent.CS.cs != fz_device_gray(ctx) || gstate->sent.SC.pat || gstate->sent.SC.shd || gstate->sent.SC.n != 1 || gstate->pending.SC.c[0] != gstate->sent.SC.c[0]))
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_G)
				p->super.chain->op_G(ctx, p->super.chain, gstate->pending.SC.c[0]);
			goto done_SC;
		}
		if (gstate->pending.CS.cs == fz_device_rgb(ctx) && !gstate->pending.SC.pat && !gstate->pending.SC.shd && gstate->pending.SC.n == 3 &&
			(gstate->sent.CS.cs != fz_device_rgb(ctx) || gstate->sent.SC.pat || gstate->sent.SC.shd || gstate->sent.SC.n != 3 || gstate->pending.SC.c[0] != gstate->sent.SC.c[0] ||
				gstate->pending.SC.c[1] != gstate->sent.SC.c[1] || gstate->pending.SC.c[2] != gstate->sent.SC.c[2]))
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_RG)
				p->super.chain->op_RG(ctx, p->super.chain, gstate->pending.SC.c[0], gstate->pending.SC.c[1], gstate->pending.SC.c[2]);
			goto done_SC;
		}
		if (gstate->pending.CS.cs == fz_device_cmyk(ctx) && !gstate->pending.SC.pat && !gstate->pending.SC.shd && gstate->pending.SC.n == 4 &&
			(gstate->sent.CS.cs != fz_device_cmyk(ctx) || gstate->sent.SC.pat || gstate->sent.SC.shd || gstate->sent.SC.n != 4 || gstate->pending.SC.c[0] != gstate->sent.SC.c[0] ||
				gstate->pending.SC.c[1] != gstate->sent.SC.c[1] || gstate->pending.SC.c[2] != gstate->sent.SC.c[2] || gstate->pending.SC.c[3] != gstate->sent.SC.c[3]))
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_K)
				p->super.chain->op_K(ctx, p->super.chain, gstate->pending.SC.c[0], gstate->pending.SC.c[1], gstate->pending.SC.c[2], gstate->pending.SC.c[3]);
			goto done_SC;
		}

		new_cs = strcmp(gstate->pending.CS.name, gstate->sent.CS.name);
		if (new_cs)
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_CS)
				p->super.chain->op_CS(ctx, p->super.chain, gstate->pending.CS.name, gstate->pending.CS.cs);
		}

		/* pattern or shading */
		if (gstate->pending.SC.name[0])
		{
			const char *name = pattern_to_send(ctx, p, &gstate->pending.SC, &gstate->sent.SC);
			int emit = new_cs;
			if (strcmp(name, gstate->sent.SC.shown))
				emit = 1;
			if (gstate->pending.SC.n != gstate->sent.SC.n)
				emit = 1;
			else
				for (i = 0; i < gstate->pending.SC.n; ++i)
					if (gstate->pending.SC.c[i] != gstate->sent.SC.c[i])
						emit = 1;
			if (emit)
			{
				gstate = ensure_pushed(ctx, p);
				if (!strcmp(name, gstate->pending.SC.name))
					copy_resource(ctx, p, PDF_NAME(Pattern), name);
				if (gstate->pending.SC.pat)
					if (p->super.chain->op_SC_pattern)
						p->super.chain->op_SC_pattern(ctx, p->super.chain, name, gstate->pending.SC.pat, gstate->pending.SC.n, gstate->pending.SC.c);
				if (gstate->pending.SC.shd)
					if (p->super.chain->op_SC_shade)
						p->super.chain->op_SC_shade(ctx, p->super.chain, name, gstate->pending.SC.shd);
			}
			fz_strlcpy(gstate->pending.SC.shown, name, sizeof gstate->pending.SC.shown);
		}

		/* plain color */
		else
		{
			int emit = new_cs;
			if (gstate->pending.SC.n != gstate->sent.SC.n)
				emit = 1;
			else
				for (i = 0; i < gstate->pending.SC.n; ++i)
					if (gstate->pending.SC.c[i] != gstate->sent.SC.c[i])
						emit = 1;
			if (emit && gstate->pending.SC.n > 0)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_SC_color)
					p->super.chain->op_SC_color(ctx, p->super.chain, gstate->pending.SC.n, gstate->pending.SC.c);
			}
		}

done_SC:
		gstate->sent.CS = gstate->pending.CS;
		gstate->sent.SC = gstate->pending.SC;
	}

	if (flush & FLUSH_STROKE)
	{
		if (gstate->pending.stroke.linecap != gstate->sent.stroke.linecap)
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_J)
				p->super.chain->op_J(ctx, p->super.chain, gstate->pending.stroke.linecap);
		}
		if (gstate->pending.stroke.linejoin != gstate->sent.stroke.linejoin)
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_j)
				p->super.chain->op_j(ctx, p->super.chain, gstate->pending.stroke.linejoin);
		}
		if (gstate->pending.stroke.linewidth != gstate->sent.stroke.linewidth)
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_w)
				p->super.chain->op_w(ctx, p->super.chain, gstate->pending.stroke.linewidth);
		}
		if (gstate->pending.stroke.miterlimit != gstate->sent.stroke.miterlimit)
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_M)
				p->super.chain->op_M(ctx, p->super.chain, gstate->pending.stroke.miterlimit);
		}
		gstate->sent.stroke = gstate->pending.stroke;
	}

	if (flush & FLUSH_TEXT)
	{
		if (p->BT_pending)
		{
			gstate = ensure_pushed(ctx, p);
			if (p->super.chain->op_BT)
				p->super.chain->op_BT(ctx, p->super.chain);
			p->BT_pending = 0;
			p->in_BT = 1;
			p->text_sent = 0;
			p->text_removed = 0;
		}
		if (p->in_BT || (flush & FLUSH_TEXT_STATE))
		{
			if (gstate->pending.text.char_space != gstate->sent.text.char_space)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_Tc)
					p->super.chain->op_Tc(ctx, p->super.chain, gstate->pending.text.char_space);
			}
			if (gstate->pending.text.word_space != gstate->sent.text.word_space)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_Tw)
					p->super.chain->op_Tw(ctx, p->super.chain, gstate->pending.text.word_space);
			}
			if (gstate->pending.text.scale != gstate->sent.text.scale)
			{
				/* The value of scale in the gstate is divided by 100 from what is written in the file */
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_Tz)
					p->super.chain->op_Tz(ctx, p->super.chain, gstate->pending.text.scale*100);
			}
			if (gstate->pending.text.leading != gstate->sent.text.leading)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_TL)
					p->super.chain->op_TL(ctx, p->super.chain, gstate->pending.text.leading);
			}
			if (gstate->pending.text.font != gstate->sent.text.font ||
				gstate->pending.text.size != gstate->sent.text.size ||
				gstate->pending.text.fontname != gstate->sent.text.fontname)
			{
				gstate = ensure_pushed(ctx, p);
				copy_font(ctx, p);
				if (p->super.chain->op_Tf)
					p->super.chain->op_Tf(ctx, p->super.chain, fz_cstring_from_string(gstate->pending.text.fontname), gstate->pending.text.font, gstate->pending.text.size);
			}
			if (gstate->pending.text.render != gstate->sent.text.render)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_Tr)
					p->super.chain->op_Tr(ctx, p->super.chain, gstate->pending.text.render);
			}
			if (gstate->pending.text.rise != gstate->sent.text.rise)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_Ts)
					p->super.chain->op_Ts(ctx, p->super.chain, gstate->pending.text.rise);
			}
			text_state_is_sent(ctx, gstate);
		}
		if (p->in_BT)
		{
			if (p->Td_pending != 0)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_Td)
					p->super.chain->op_Td(ctx, p->super.chain, p->Td_value.x, p->Td_value.y);
				p->Tm_pending = 0;
				p->Td_pending = 0;
			}
			else if (p->Tm_pending != 0)
			{
				gstate = ensure_pushed(ctx, p);
				if (p->super.chain->op_Tm)
					p->super.chain->op_Tm(ctx, p->super.chain, p->tos.tlm.a, p->tos.tlm.b, p->tos.tlm.c, p->tos.tlm.d, p->tos.tlm.e, p->tos.tlm.f);
				p->Tm_pending = 0;
			}
		}
	}
}

fz_rect
pdf_letter_box(fz_context *ctx, fz_font *font, int gid, int wmode)
{
	float advance = gid < 0 ? 1 : fz_advance_glyph(ctx, font, gid, wmode);
	fz_rect widest = wmode ? fz_font_bbox(ctx, font) : fz_empty_rect;

	float low = wmode ? 0 : fz_font_descender(ctx, font);
	float high = wmode ? advance : fz_font_ascender(ctx, font);
	float left = wmode ? widest.x0 : 0;
	float right = wmode ? widest.x1 : advance;

	/* An odd font has a width below 0, which would give no area at all. */
	return fz_make_rect(fz_min(left, right), fz_min(low, high), fz_max(left, right), fz_max(low, high));
}

static int
filter_show_char(fz_context *ctx, pdf_sanitize_processor *p, int cid, int *unicode)
{
	int shown = cid >= 0;
	filter_gstate *gstate = p->gstate;
	pdf_font_desc *fontdesc = gstate->pending.text.font;
	fz_matrix trm;
	int ucsbuf[PDF_MRANGE_CAP];
	int ucslen;
	int remove = 0;
	float adv;

	/* Cove: a code that the font has no letter for shows nothing and takes no
	 * room, but other programs can read it, so it goes where a letter would. */
	(void)pdf_tos_make_trm(ctx, &p->tos, &gstate->pending.text, fontdesc, shown ? cid : 0, &trm, &adv);
	if (!shown)
	{
		p->tos.gid = -1;
		p->tos.char_tx = p->tos.char_ty = 0;
	}

	ucslen = 0;
	if (shown && fontdesc->to_unicode)
		ucslen = pdf_lookup_cmap_full(fontdesc->to_unicode, cid, ucsbuf);
	if (shown && ucslen == 0 && (size_t)cid < fontdesc->cid_to_ucs_len)
	{
		ucsbuf[0] = fontdesc->cid_to_ucs[cid];
		ucslen = 1;
	}
	if (ucslen == 0 || ucsbuf[0] == 0)
	{
		ucsbuf[0] = FZ_REPLACEMENT_CHARACTER;
		ucslen = 1;
	}
	*unicode = ucsbuf[0];

	if (p->options->text_filter || p->options->culler)
	{
		fz_matrix ctm;
		fz_rect bbox = pdf_letter_box(ctx, fontdesc->font, p->tos.gid, fontdesc->wmode);

		ctm = fz_concat(gstate->pending.ctm, gstate->sent.ctm);
		ctm = fz_concat(ctm, p->transform);

		p->options->letters++;
		if (p->options->text_filter)
			remove = p->options->text_filter(ctx, p->options->opaque, ucsbuf, ucslen, trm, ctm, bbox, gstate->pending.text.render, gstate->ca, gstate->CA);
		if (p->options->culler && !remove)
		{
			ctm = fz_concat(trm, ctm);
			bbox = fz_transform_rect(bbox, ctm);
			remove = p->options->culler(ctx, p->options->opaque, bbox, FZ_CULL_GLYPH);
		}
	}

	pdf_tos_move_after_char(ctx, &p->tos);
	p->options->removed += !!remove;

	return remove;
}

static void
filter_show_space(fz_context *ctx, pdf_sanitize_processor *p, float tadj)
{
	filter_gstate *gstate = p->gstate;
	pdf_font_desc *fontdesc = gstate->pending.text.font;

	if (fontdesc->wmode == 0)
		p->tos.tm = fz_pre_translate(p->tos.tm, tadj * gstate->pending.text.scale, 0);
	else
		p->tos.tm = fz_pre_translate(p->tos.tm, 0, tadj);
}

/* Cove: how many of the len bytes of text a letter shown on the page
 * accounts for, or -1 when it is not what comes next. */
int
pdf_match_tag_text(const char *text, size_t len, int uni)
{
	size_t at = 0;
	int rune = 32;

	/* PDF often leaves out the spaces that the text has. */
	while (rune == 32 && at < len)
	{
		at += fz_chartorune(&rune, text + at);
		if (rune == uni)
			return (int)at;
		if (uni == 32)
			break;
	}
	/* A space on the page that the text lacks accounts for nothing. */
	return uni == 32 ? 0 : -1;
}

static void
walk_string(fz_context *ctx, int uni, int remove, editable_str *str)
{
	char *s;
	size_t len;
	int n;

	if (str->utf8 == NULL || str->pos == -1)
		return;

	s = &str->utf8[str->pos];
	len = strlen(s);
	n = pdf_match_tag_text(s, len, uni);
	if (n < 0)
		/* No point in tracking through any more. */
		str->pos = -1;
	else if (!remove)
		str->pos += n;
	else if (n > 0)
	{
		memmove(s, s + n, len - n + 1);
		str->edited = 1;
	}
}

/* Cove: forget every description a structure element and those around it give
 * of their content, since each can repeat words that were removed. */
static void
forget_struct_text(fz_context *ctx, pdf_obj *obj)
{
	int depth;

	/* A damaged file can name a parent that it lacks. */
	for (depth = 0; pdf_is_dict(ctx, obj) && depth < 100; ++depth)
	{
		pdf_dict_del(ctx, obj, PDF_NAME(E));
		pdf_dict_del(ctx, obj, PDF_NAME(T));
		pdf_dict_del(ctx, obj, PDF_NAME(Alt));
		pdf_dict_del(ctx, obj, PDF_NAME(ActualText));
		obj = pdf_dict_get(ctx, obj, PDF_NAME(P));
	}
}

static void
forget_tag_text(fz_context *ctx, tag_record *tr)
{
	forget_struct_text(ctx, tr->mcid_obj);
	pdf_drop_obj(ctx, tr->mcid_obj);
	tr->mcid_obj = NULL;
	fz_free(ctx, tr->alt.utf8);
	tr->alt.utf8 = NULL;
	fz_free(ctx, tr->actualtext.utf8);
	tr->actualtext.utf8 = NULL;
}

/* Cove: a picture or form that lost something cannot be matched letter by
 * letter with the words its tags give for it. */
static void
forget_tags_if_removed(fz_context *ctx, pdf_sanitize_processor *p, int removed_before)
{
	tag_record *tr;

	if (p->options->removed == removed_before)
		return;
	for (tr = p->pending_tags; tr != NULL; tr = tr->prev)
		forget_tag_text(ctx, tr);
	for (tr = p->current_tags; tr != NULL; tr = tr->prev)
		forget_tag_text(ctx, tr);
}

/* Cove: whether nothing drawn now can show. What the crop of a removed shape
 * hides is taken out with it, so its tags go as well. */
static int
clipped_away(fz_context *ctx, pdf_sanitize_processor *p)
{
	if (!fz_is_empty_rect(p->gstate->clip_rect))
		return 0;
	if (p->gstate->clip_removed)
	{
		p->options->removed++;
		forget_tags_if_removed(ctx, p, p->options->removed - 1);
	}
	return 1;
}

/* For a given character we've processed (removed or not)
 * consider it in the tag_record. Try and step over it in
 * the Alt or ActualText strings, removing if possible.
 * If we can't marry up the Alt/ActualText strings with
 * what we're meeting, just take the easy route and delete
 * the whole lot. */
static void
mcid_char_imp(fz_context *ctx, pdf_sanitize_processor *p, tag_record *tr, int uni, int remove)
{
	if (tr->mcid_obj == NULL)
		/* No object, or already deleted */
		return;

	if (remove)
	{
		/* Remove the expanded abbreviation, if there is one. */
		pdf_dict_del(ctx, tr->mcid_obj, PDF_NAME(E));
		/* Remove the structure title, if there is one. */
		pdf_dict_del(ctx, tr->mcid_obj, PDF_NAME(T));
		forget_struct_text(ctx, pdf_dict_get(ctx, tr->mcid_obj, PDF_NAME(P)));
	}

	/* Edit the Alt string */
	walk_string(ctx, uni, remove, &tr->alt);

	/* Edit the ActualText string */
	walk_string(ctx, uni, remove, &tr->actualtext);

	/* If we're removing a character, and either of the strings
	 * haven't matched up to what we were expecting, then just
	 * delete the whole string. */
	if (remove)
		remove = (tr->alt.pos == -1 || tr->actualtext.pos == -1);
	else if (tr->alt.pos >= 0 || tr->actualtext.pos >= 0)
	{
		/* The strings are making sense so far */
		remove = 0;
	}

	if (remove)
	{
		/* Anything else we have to err on the side of caution and
		 * delete everything that might leak info. Cove: both strings,
		 * as an edit to the one that did match is not written yet. */
		forget_tag_text(ctx, tr);
	}
}

/* For every character that is processed, consider that character in
 * every pending/current MCID. */
static void
mcid_char(fz_context *ctx, pdf_sanitize_processor *p, int uni, int remove)
{
	tag_record *tr  = p->pending_tags;

	for (tr = p->pending_tags; tr != NULL; tr = tr->prev)
		mcid_char_imp(ctx, p, tr, uni, remove);
	for (tr = p->current_tags; tr != NULL; tr = tr->prev)
		mcid_char_imp(ctx, p, tr, uni, remove);
}

static void
update_struct_text(fz_context *ctx, pdf_obj *obj, pdf_obj *key, editable_str *str)
{
	if (!str->edited)
		return;
	/* Cove: words left over after the last letter may belong to the
	 * removed ones, so an unfinished string goes altogether. */
	if (str->pos == -1 || str->utf8[str->pos])
		pdf_dict_del(ctx, obj, key);
	else
		pdf_dict_put_text_string(ctx, obj, key, str->utf8);
}

static void
update_mcid(fz_context *ctx, tag_record *tag)
{
	if (tag == NULL || tag->mcid_obj == NULL)
		return;
	update_struct_text(ctx, tag->mcid_obj, PDF_NAME(Alt), &tag->alt);
	update_struct_text(ctx, tag->mcid_obj, PDF_NAME(ActualText), &tag->actualtext);
}

/* Process a string (from buf, of length len), from position *pos onwards.
 * Stop when we hit the end, or when we find a character to remove. The
 * caller will restart us again later. On exit, *pos = the point we got to,
 * *inc = The number of bytes to skip to step over the next character (unless
 * we hit the end).
 */
static void
filter_string_to_segment(fz_context *ctx, pdf_sanitize_processor *p, unsigned char *buf, size_t len, size_t *pos, int *inc, int *removed_space)
{
	filter_gstate *gstate = p->gstate;
	pdf_font_desc *fontdesc = gstate->pending.text.font;
	unsigned char *end = buf + len;
	unsigned int cpt;
	int cid;
	int remove;

	buf += *pos;

	*removed_space = 0;

	while (buf < end)
	{
		int uni;
		*inc = pdf_decode_cmap(fontdesc->encoding, buf, end, &cpt);
		buf += *inc;

		cid = pdf_lookup_cmap(fontdesc->encoding, cpt);
		remove = filter_show_char(ctx, p, cid, &uni);
		if (!remove)
			keep_letter_resources(ctx, p);

		/* FIXME: Should check for marking/non-marking! For
		 * now assume space is the only non-marking. */
		if (cpt != 32)
		{
			if (remove)
				p->text_removed = 1;
			else
				p->text_sent = 1;
		}

		if (cpt == 32 && *inc == 1)
			filter_show_space(ctx, p, gstate->pending.text.word_space);

		/* For every character we process (whether we remove it
		 * or not), we consider any MCIDs that are in effect. */
		mcid_char(ctx, p, uni, remove);
		if (remove)
		{
			*removed_space = (cpt == 32 && *inc == 1);
			return;
		}
		*pos += *inc;
	}
}

static void
adjust_text(fz_context *ctx, pdf_sanitize_processor *p, float x, float y)
{
	p->Tm_adjust -= p->tos.fontdesc->wmode == 1 ? y : x;
}

static void
adjust_for_removed_space(fz_context *ctx, pdf_sanitize_processor *p)
{
	pdf_text_state *text = &p->gstate->pending.text;
	adjust_text(ctx, p, text->word_space * text->scale, text->word_space);
}

/* Cove: the gap as TJ writes it in the size and width that count now. They can
 * have changed since it arose. Letters of no size cannot write it, so it waits. */
static float
take_adjustment(pdf_sanitize_processor *p)
{
	pdf_text_state *text = &p->gstate->pending.text;
	float unit = p->tos.fontdesc->wmode == 1 ? text->size : text->size * text->scale;
	float adjust;

	if (unit == 0)
		return 0;
	adjust = p->Tm_adjust / unit * 1000;
	p->Tm_adjust = 0;
	return adjust;
}

static void
flush_adjustment(fz_context *ctx, pdf_sanitize_processor *p)
{
	float adjust = take_adjustment(p);
	pdf_obj *arr;

	if (adjust == 0)
		return;

	arr = pdf_new_array(ctx, p->doc, 1);
	fz_try(ctx)
	{
		pdf_array_push_real(ctx, arr, adjust);
		if (p->super.chain->op_TJ)
			p->super.chain->op_TJ(ctx, p->super.chain, arr);
	}
	fz_always(ctx)
		pdf_drop_obj(ctx, arr);
	fz_catch(ctx)
		fz_rethrow(ctx);
}

static void
push_adjustment_to_array(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *arr)
{
	float adjust = take_adjustment(p);

	if (adjust != 0)
		pdf_array_push_real(ctx, arr, adjust);
}

static void
filter_show_string(fz_context *ctx, pdf_sanitize_processor *p, unsigned char *buf, size_t len)
{
	filter_gstate *gstate = p->gstate;
	pdf_font_desc *fontdesc = gstate->pending.text.font;
	int inc, removed_space;
	size_t i;

	if (!fontdesc)
		return;

	p->tos.fontdesc = fontdesc;
	i = 0;
	while (i < len)
	{
		size_t start = i;
		filter_string_to_segment(ctx, p, buf, len, &i, &inc, &removed_space);
		if (start != i)
		{
			/* We have *some* chars to send at least */
			filter_flush(ctx, p, FLUSH_ALL);
			flush_adjustment(ctx, p);
			if (p->super.chain->op_Tj)
				p->super.chain->op_Tj(ctx, p->super.chain, (char *)buf+start, i-start);
		}
		if (i != len)
		{
			adjust_text(ctx, p, p->tos.char_tx, p->tos.char_ty);
			i += inc;
		}
		if (removed_space)
			adjust_for_removed_space(ctx, p);
	}
}

static void
filter_show_text(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *text)
{
	filter_gstate *gstate = p->gstate;
	pdf_font_desc *fontdesc = gstate->pending.text.font;
	int i, n;
	pdf_obj *new_arr;
	pdf_document *doc;

	if (!fontdesc)
		return;

	if (pdf_is_string(ctx, text))
	{
		filter_show_string(ctx, p, (unsigned char *)pdf_to_str_buf(ctx, text), pdf_to_str_len(ctx, text));
		return;
	}
	if (!pdf_is_array(ctx, text))
		return;

	p->tos.fontdesc = fontdesc;
	n = pdf_array_len(ctx, text);
	doc = pdf_get_bound_document(ctx, text);
	new_arr = pdf_new_array(ctx, doc, 4);
	fz_try(ctx)
	{
		for (i = 0; i < n; i++)
		{
			pdf_obj *item = pdf_array_get(ctx, text, i);
			if (pdf_is_string(ctx, item))
			{
				unsigned char *buf = (unsigned char *)pdf_to_str_buf(ctx, item);
				size_t len = pdf_to_str_len(ctx, item);
				size_t j = 0;
				int removed_space;
				while (j < len)
				{
					int inc;
					size_t start = j;
					filter_string_to_segment(ctx, p, buf, len, &j, &inc, &removed_space);
					if (start != j)
					{
						/* We have *some* chars to send at least */
						filter_flush(ctx, p, FLUSH_ALL);
						push_adjustment_to_array(ctx, p, new_arr);
						pdf_array_push_string(ctx, new_arr, (char *)buf+start, j-start);
					}
					if (j != len)
					{
						adjust_text(ctx, p, p->tos.char_tx, p->tos.char_ty);
						j += inc;
					}
					if (removed_space)
						adjust_for_removed_space(ctx, p);
				}
			}
			else
			{
				/* Cove: not the state from above, which a flush can have left. */
				float tadj = - pdf_to_real(ctx, item) * p->gstate->pending.text.size * 0.001f;
				float tx = fontdesc->wmode == 0 ? tadj * p->gstate->pending.text.scale : 0;
				float ty = fontdesc->wmode == 0 ? 0 : tadj;
				adjust_text(ctx, p, tx, ty);
				p->tos.tm = fz_pre_translate(p->tos.tm, tx, ty);
			}
		}
		if (p->super.chain->op_TJ && pdf_array_len(ctx, new_arr))
			p->super.chain->op_TJ(ctx, p->super.chain, new_arr);
	}
	fz_always(ctx)
		pdf_drop_obj(ctx, new_arr);
	fz_catch(ctx)
		fz_rethrow(ctx);
}

/* general graphics state */

static void
pdf_filter_w(fz_context *ctx, pdf_processor *proc, float linewidth)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	gstate->pending.stroke.linewidth = linewidth;
}

static void
pdf_filter_j(fz_context *ctx, pdf_processor *proc, int linejoin)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	gstate->pending.stroke.linejoin = linejoin;
}

static void
pdf_filter_J(fz_context *ctx, pdf_processor *proc, int linecap)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	gstate->pending.stroke.linecap = linecap;
}

static void
pdf_filter_M(fz_context *ctx, pdf_processor *proc, float miterlimit)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	gstate->pending.stroke.miterlimit = miterlimit;
}

static void
pdf_filter_d(fz_context *ctx, pdf_processor *proc, pdf_obj *array, float phase)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_d)
		p->super.chain->op_d(ctx, p->super.chain, array, phase);
}

static void
pdf_filter_ri(fz_context *ctx, pdf_processor *proc, const char *intent)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_ri)
		p->super.chain->op_ri(ctx, p->super.chain, intent);
}

static void
pdf_filter_gs_OP(fz_context *ctx, pdf_processor *proc, int b)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_gs_OP)
		p->super.chain->op_gs_OP(ctx, p->super.chain, b);
}

static void
pdf_filter_gs_op(fz_context *ctx, pdf_processor *proc, int b)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_gs_op)
		p->super.chain->op_gs_op(ctx, p->super.chain, b);
}

static void
pdf_filter_gs_OPM(fz_context *ctx, pdf_processor *proc, int i)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_gs_OPM)
		p->super.chain->op_gs_OPM(ctx, p->super.chain, i);
}

static void
pdf_filter_gs_UseBlackPtComp(fz_context *ctx, pdf_processor *proc, pdf_obj *name)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_gs_UseBlackPtComp)
		p->super.chain->op_gs_UseBlackPtComp(ctx, p->super.chain, name);
}

static void
pdf_filter_i(fz_context *ctx, pdf_processor *proc, float flatness)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_i)
		p->super.chain->op_i(ctx, p->super.chain, flatness);
}

static pdf_obj *
soft_mask_group(fz_context *ctx, pdf_obj *extgstate)
{
	pdf_obj *group = pdf_dict_get(ctx, pdf_dict_get(ctx, extgstate, PDF_NAME(SMask)), PDF_NAME(G));
	return pdf_is_stream(ctx, group) ? group : NULL;
}

/* Cove: what a copy for a redaction was made of, and for which place. */
typedef struct
{
	pdf_obj *of;
	fz_matrix place;
} copy_key;

static const char *
find_copy(fz_context *ctx, pdf_sanitize_processor *p, const copy_key *key)
{
	return p->copies ? fz_hash_find(ctx, p->copies, key) : NULL;
}

static void
remember_copy(fz_context *ctx, pdf_sanitize_processor *p, const copy_key *key, const char *name)
{
	if (!p->copies)
		p->copies = fz_new_hash_table(ctx, 64, sizeof *key, -1, NULL);
	fz_hash_insert(ctx, p->copies, key, (void *)name);
}

/* Cove: name, in the new list of the kind, stands for key from now on. */
static void
note_copy(fz_context *ctx, pdf_sanitize_processor *p, const copy_key *key, pdf_obj *kind, const char *name)
{
	pdf_obj *list = pdf_dict_get(ctx, p->new_rstack->resources, kind);
	int i, n = pdf_dict_len(ctx, list);

	/* The list keeps the text for as long as the table is there. */
	for (i = 0; i < n; i++)
		if (!strcmp(pdf_to_name(ctx, pdf_dict_get_key(ctx, list, i)), name))
			remember_copy(ctx, p, key, pdf_to_name(ctx, pdf_dict_get_key(ctx, list, i)));
}

/* Cove: a name that neither the old lists nor the new one have. */
static void
unused_name(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *kind, const char *prefix, char *buf, int len)
{
	do
		fz_snprintf(buf, len, "%s%d", prefix, ++p->last_name);
	while (pdf_lookup_resource(ctx, p->super.rstack, kind, buf) ||
		pdf_dict_gets(ctx, pdf_dict_get(ctx, p->new_rstack->resources, kind), buf));
}

/* Cove: patterns and soft masks that hold each other can ask for any number.
 * After these the check of the page says what is left. */
#define MOST_COPIES 20000

/* The numbers of the cells from lo to hi of a pattern, where one shows from view0 to view1. */
static void
cells_between(float lo, float hi, float view0, float view1, float step, float *from, float *to)
{
	step = fabsf(step);
	*from = floorf((lo - view1) / step + 0.01f) + 1;
	*to = ceilf((hi - view0) / step - 0.01f);
}

/* A pattern for what is painted now: name, or that of a copy without what only
 * shows under a redaction there. */
static const char *
redacted_pattern(fz_context *ctx, pdf_sanitize_processor *p, const char *name)
{
	pdf_obj *obj = pdf_lookup_resource(ctx, p->super.rstack, PDF_NAME(Pattern), name);
	fz_rect area = fz_intersect_rect(p->painted, p->options->page);
	fz_matrix transform = p->transform;
	copy_key key = { obj, { area.x0, area.y0, area.x1, area.y1, 0, 0 } };
	const char *made = NULL;
	/* Nothing is left out beside the redactions but words that do not show. */
	copy_key wordless = { obj, { 0, 0, 0, 0, 1, 0 } };
	int removed = p->options->removed, letters = p->options->letters;
	const pdf_cells *around = p->options->cells;
	float x0, y0, x1, y1;
	fz_matrix matrix, inverse;
	fz_rect local, view;
	pdf_cells cells;
	pdf_obj *copy = NULL;
	fz_buffer *nothing = NULL;
	char buf[40];

	if (!pdf_is_stream(ctx, obj) || fz_is_empty_rect(area))
		return name;
	made = find_copy(ctx, p, &key);
	if (made)
		return made;
	if (find_copy(ctx, p, &wordless) && !p->options->touched(ctx, p->options->opaque, area))
		return name;

	matrix = pdf_dict_get_matrix(ctx, obj, PDF_NAME(Matrix));
	view = pdf_dict_get_rect(ctx, obj, PDF_NAME(BBox));
	cells.area = area;
	cells.ctm = fz_concat(matrix, transform);
	cells.xstep = fabsf(pdf_dict_get_real(ctx, obj, PDF_NAME(XStep)));
	cells.ystep = fabsf(pdf_dict_get_real(ctx, obj, PDF_NAME(YStep)));
	/* As in pdf_load_pattern. */
	if (cells.xstep == 0)
		cells.xstep = view.x1 > view.x0 ? view.x1 - view.x0 : 1;
	if (cells.ystep == 0)
		cells.ystep = view.y1 > view.y0 ? view.y1 - view.y0 : 1;
	if (fz_try_invert_matrix(&inverse, cells.ctm))
		return name;
	local = fz_transform_rect(area, inverse);
	cells_between(local.x0, local.x1, view.x0, view.x1, cells.xstep, &x0, &x1);
	cells_between(local.y0, local.y1, view.y0, view.y1, cells.ystep, &y0, &y1);
	if (!(x1 > x0 && y1 > y0 && fz_max(fabsf(x0), fabsf(x1)) < 1e6f && fz_max(fabsf(y0), fabsf(y1)) < 1e6f))
		return name;
	if (p->options->copies++ >= MOST_COPIES)
		return name;
	cells.x0 = x0;
	cells.y0 = y0;
	cells.x1 = x1;
	cells.y1 = y1;
	cells.single = cells.x1 - cells.x0 == 1 && cells.y1 - cells.y0 == 1;
	if (cells.single)
	{
		/* One cell is like a form, drawn where that cell is. */
		if (fz_try_invert_matrix(&inverse, matrix))
			return name;
		cells.ctm = fz_concat(fz_translate(x0 * cells.xstep, y0 * cells.ystep), cells.ctm);
		transform = fz_concat(inverse, cells.ctm);
		cells.x0 = cells.y0 = 0;
		cells.x1 = cells.y1 = 1;
	}
	p->options->cells = &cells;

	fz_var(copy);
	fz_var(nothing);
	fz_try(ctx)
	{
		copy = pdf_filter_xobject_instance(ctx, obj, &p->super, transform, p->global_options, p->form_ancestors);
		if (!copy)
		{
			/* A pattern inside itself shows nothing. */
			copy = pdf_add_object_drop(ctx, p->doc, pdf_copy_dict(ctx, obj));
			pdf_dict_put_dict(ctx, copy, PDF_NAME(Resources), 0);
			nothing = fz_new_buffer(ctx, 1);
			pdf_update_stream(ctx, p->doc, copy, nothing, 0);
			p->options->removed++;
		}
		if (p->options->removed != removed)
		{
			unused_name(ctx, p, PDF_NAME(Pattern), "Pt", buf, sizeof buf);
			add_resource(ctx, p, PDF_NAME(Pattern), buf, copy);
			note_copy(ctx, p, &key, PDF_NAME(Pattern), buf);
			forget_tags_if_removed(ctx, p, removed);
			made = find_copy(ctx, p, &key);
		}
		else if (p->options->letters == letters)
			remember_copy(ctx, p, &wordless, "");
	}
	fz_always(ctx)
	{
		p->options->cells = around;
		fz_drop_buffer(ctx, nothing);
		pdf_drop_obj(ctx, copy);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	return made ? made : name;
}

/* Which pattern to paint with. When nothing is painted yet, that sent last does. */
static const char *
pattern_to_send(fz_context *ctx, pdf_sanitize_processor *p, const pdf_filter_gstate_sc *pending, const pdf_filter_gstate_sc *sent)
{
	if (!p->options->touched || !pending->pat || (p->options->cells && !p->options->cells->single))
		return pending->name;
	if (!fz_is_infinite_rect(p->painted))
		return redacted_pattern(ctx, p, pending->name);
	return !strcmp(pending->name, sent->name) && sent->shown[0] ? sent->shown : pending->name;
}

/* A soft mask group is shared by name, like a form. Give this use its own
 * copy, so an image inside can change without changing any other use. Cove:
 * a redaction needs one only if it took something out, or else this is 0. */
static int
filter_mask_instance(fz_context *ctx, pdf_sanitize_processor *p, const char *name, pdf_obj *extgstate, pdf_obj *group)
{
	fz_matrix transform = fz_concat(p->gstate->sent.ctm, p->transform);
	pdf_obj *copy = NULL, *mask = NULL, *state = NULL;
	copy_key key = { extgstate, transform };
	const char *made = find_copy(ctx, p, &key);
	int removed = p->options->removed, changed = 1;
	char buf[40];

	fz_var(copy);
	fz_var(mask);
	fz_var(state);
	fz_var(changed);
	if (made)
	{
		if (p->super.chain->op_gs_begin)
			p->super.chain->op_gs_begin(ctx, p->super.chain, made, extgstate);
		return 1;
	}
	/* The new state joins the original ones, so avoid their names too. */
	unused_name(ctx, p, PDF_NAME(ExtGState), "Gm", buf, sizeof buf);
	if (p->options->mask_group)
		p->options->mask_group(ctx, p->options->opaque, 1);
	fz_try(ctx)
	{
		copy = pdf_filter_xobject_instance(ctx, group, &p->super, transform,
			p->global_options, p->form_ancestors);
		if (!p->mask_calls && copy && p->options->removed == removed)
			changed = 0;
		else
		{
			forget_tags_if_removed(ctx, p, removed);
			state = pdf_copy_dict(ctx, extgstate);
			if (copy)
			{
				mask = pdf_copy_dict(ctx, pdf_dict_get(ctx, extgstate, PDF_NAME(SMask)));
				pdf_dict_put(ctx, mask, PDF_NAME(G), copy);
				pdf_dict_put(ctx, state, PDF_NAME(SMask), mask);
			}
			else
				pdf_dict_del(ctx, state, PDF_NAME(SMask));
			add_resource(ctx, p, PDF_NAME(ExtGState), buf, state);
			if (p->mask_calls)
			{
				pdf_array_push_name(ctx, p->mask_calls, name);
				pdf_array_push_name(ctx, p->mask_calls, buf);
			}
			else
				note_copy(ctx, p, &key, PDF_NAME(ExtGState), buf);
			if (p->super.chain->op_gs_begin)
				p->super.chain->op_gs_begin(ctx, p->super.chain, buf, state);
		}
	}
	fz_always(ctx)
	{
		if (p->options->mask_group)
			p->options->mask_group(ctx, p->options->opaque, 0);
		pdf_drop_obj(ctx, state);
		pdf_drop_obj(ctx, mask);
		pdf_drop_obj(ctx, copy);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
	return changed;
}

/* Cove: whether what a redaction would take out can be in the group. */
static int
mask_is_touched(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *group)
{
	fz_matrix ctm = fz_concat(pdf_xobject_matrix(ctx, group), fz_concat(p->gstate->sent.ctm, p->transform));

	/* What one cell has can be under a redaction in another. */
	return p->options->touched && p->options->copies++ < MOST_COPIES && ((p->options->cells && !p->options->cells->single) || p->options->touched(ctx, p->options->opaque, fz_transform_rect(pdf_xobject_bbox(ctx, group), ctm)));
}

static void
pdf_filter_gs_begin(fz_context *ctx, pdf_processor *proc, const char *name, pdf_obj *extgstate)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	pdf_obj *group;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_NO_COLOR | FLUSH_OP | FLUSH_TEXT_STATE);
	group = soft_mask_group(ctx, extgstate);
	if (group && (p->mask_calls || mask_is_touched(ctx, p, group)) && filter_mask_instance(ctx, p, name, extgstate, group))
		return;
	if (p->super.chain->op_gs_begin)
		p->super.chain->op_gs_begin(ctx, p->super.chain, name, extgstate);
	copy_resource(ctx, p, PDF_NAME(ExtGState), name);
}

static void
pdf_filter_gs_BM(fz_context *ctx, pdf_processor *proc, const char *blendmode)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	if (p->super.chain->op_gs_BM)
		p->super.chain->op_gs_BM(ctx, p->super.chain, blendmode);
}

static void
pdf_filter_gs_CA(fz_context *ctx, pdf_processor *proc, float alpha)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	p->gstate->CA = alpha;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	if (p->super.chain->op_gs_CA)
		p->super.chain->op_gs_CA(ctx, p->super.chain, alpha);
}

static void
pdf_filter_gs_ca(fz_context *ctx, pdf_processor *proc, float alpha)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	p->gstate->ca = alpha;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	if (p->super.chain->op_gs_ca)
		p->super.chain->op_gs_ca(ctx, p->super.chain, alpha);
}

static void
pdf_filter_gs_SMask(fz_context *ctx, pdf_processor *proc, pdf_obj *smask, fz_colorspace *smask_cs, float *bc, int luminosity, pdf_obj *tr)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	if (p->super.chain->op_gs_SMask)
		p->super.chain->op_gs_SMask(ctx, p->super.chain, smask, smask_cs, bc, luminosity, tr);
}

static void
pdf_filter_gs_end(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	if (p->super.chain->op_gs_end)
		p->super.chain->op_gs_end(ctx, p->super.chain);

	/* Cove: what the graphics state set holds for the reader too. Its font has
	 * no name that could be written. */
	p->gstate->sent.stroke = p->gstate->pending.stroke;
	text_state_is_sent(ctx, p->gstate);
}

/* special graphics state */

static void
pdf_filter_q(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	filter_push(ctx, p);
	p->own_q++;
}

static void
pdf_filter_cm(fz_context *ctx, pdf_processor *proc, float a, float b, float c, float d, float e, float f)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;
	fz_matrix ctm;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	/* If we're being given an identity matrix, don't bother sending it */
	if (a == 1 && b == 0 && c == 0 && d == 1 && e == 0 && f == 0)
		return;

	ctm.a = a;
	ctm.b = b;
	ctm.c = c;
	ctm.d = d;
	ctm.e = e;
	ctm.f = f;

	gstate->pending.ctm = fz_concat(ctm, gstate->pending.ctm);
}

/* path construction */

static void
pdf_filter_m(fz_context *ctx, pdf_processor *proc, float x, float y)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_moveto(ctx, p->path, x, y);
}

static void
pdf_filter_l(fz_context *ctx, pdf_processor *proc, float x, float y)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_lineto(ctx, p->path, x, y);
}

static void
pdf_filter_c(fz_context *ctx, pdf_processor *proc, float x1, float y1, float x2, float y2, float x3, float y3)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_curveto(ctx, p->path, x1, y1, x2, y2, x3, y3);
}

static void
pdf_filter_v(fz_context *ctx, pdf_processor *proc, float x2, float y2, float x3, float y3)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_curvetov(ctx, p->path, x2, y2, x3, y3);
}

static void
pdf_filter_y(fz_context *ctx, pdf_processor *proc, float x1, float y1, float x3, float y3)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_curvetoy(ctx, p->path, x1, y1, x3, y3);
}

static void
pdf_filter_h(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_closepath(ctx, p->path);
}

static void
pdf_filter_re(fz_context *ctx, pdf_processor *proc, float x, float y, float w, float h)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_rectto(ctx, p->path, x, y, x+w, y+h);
}

/* path painting */

static void
cull_replay_moveto(fz_context *ctx, void *arg, float x, float y)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)arg;

	if (p->super.chain->op_m)
		p->super.chain->op_m(ctx, p->super.chain, x, y);
}

static void cull_replay_lineto(fz_context *ctx, void *arg, float x, float y)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)arg;

	if (p->super.chain->op_l)
		p->super.chain->op_l(ctx, p->super.chain, x, y);
}

static void
cull_replay_curveto(fz_context *ctx, void *arg, float x1, float y1, float x2, float y2, float x3, float y3)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)arg;

	if (p->super.chain->op_c)
		p->super.chain->op_c(ctx, p->super.chain, x1, y1, x2, y2, x3, y3);
}

static void
cull_replay_closepath(fz_context *ctx, void *arg)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)arg;

	if (p->super.chain->op_h)
		p->super.chain->op_h(ctx, p->super.chain);
}

static void
cull_replay_curvetov(fz_context *ctx, void *arg, float x2, float y2, float x3, float y3)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)arg;

	if (p->super.chain->op_v)
		p->super.chain->op_v(ctx, p->super.chain, x2, y2, x3, y3);
}

static void
cull_replay_curvetoy(fz_context *ctx, void *arg, float x1, float y1, float x3, float y3)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)arg;

	if (p->super.chain->op_y)
		p->super.chain->op_y(ctx, p->super.chain, x1, y1, x3, y3);
}

static void
cull_replay_rectto(fz_context *ctx, void *arg, float x1, float y1, float x2, float y2)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)arg;

	if (p->super.chain->op_re)
		p->super.chain->op_re(ctx, p->super.chain, x1, y1, x2-x1, y2-y1);
}

typedef struct
{
	pdf_sanitize_processor *p;
	fz_stroke_state *sstate;
	fz_path *segment;
	fz_matrix ctm;
	int any_sent;
	int type;
	int flush;
} segmenter_data_t;

static const fz_path_walker cull_replay_walker = {
	cull_replay_moveto,
	cull_replay_lineto,
	cull_replay_curveto,
	cull_replay_closepath,
	NULL /* quad */,
	cull_replay_curvetov,
	cull_replay_curvetoy,
	cull_replay_rectto
};

static void
end_segment(fz_context *ctx, segmenter_data_t *sd)
{
	fz_rect r;
	const fz_stroke_state *st;

	if (sd->segment == NULL)
		return;

	st = (sd->type == FZ_CULL_PATH_STROKE || sd->type == FZ_CULL_PATH_FILL_STROKE) ? sd->sstate : NULL;
	r = fz_bound_path(ctx, sd->segment, st, sd->ctm);

	if (sd->p->options->culler && sd->p->options->culler(ctx, sd->p->options->opaque, r, sd->type))
	{
		/* This segment can be skipped */
		sd->p->options->removed++;
	}
	else
	{
		/* Better send this segment then! */
		/* Flush, just once, at the last possible minute. */
		if (sd->flush)
		{
			filter_flush(ctx, sd->p, sd->flush);
			sd->flush = 0;
		}
		fz_walk_path(ctx, sd->segment, &cull_replay_walker, sd->p);
		sd->any_sent = 1;
	}
	fz_drop_path(ctx, sd->segment);
	sd->segment = NULL;
}

static void
cull_segmenter_moveto(fz_context *ctx, void *arg, float x, float y)
{
	segmenter_data_t *sd = (segmenter_data_t *)arg;

	end_segment(ctx, sd);
	sd->segment = fz_new_path(ctx);
	fz_moveto(ctx, sd->segment, x, y);
}

static void
cull_segmenter_lineto(fz_context *ctx, void *arg, float x, float y)
{
	segmenter_data_t *sd = (segmenter_data_t *)arg;

	fz_lineto(ctx, sd->segment, x, y);
}

static void
cull_segmenter_curveto(fz_context *ctx, void *arg, float x1, float y1, float x2, float y2, float x3, float y3)
{
	segmenter_data_t *sd = (segmenter_data_t *)arg;

	fz_curveto(ctx, sd->segment, x1, y1, x2, y2, x3, y3);
}

static void
cull_segmenter_closepath(fz_context *ctx, void *arg)
{
	segmenter_data_t *sd = (segmenter_data_t *)arg;

	fz_closepath(ctx, sd->segment);
}

static void
cull_segmenter_curvetov(fz_context *ctx, void *arg, float x2, float y2, float x3, float y3)
{
	segmenter_data_t *sd = (segmenter_data_t *)arg;

	fz_curvetov(ctx, sd->segment, x2, y2, x3, y3);
}

static void
cull_segmenter_curvetoy(fz_context *ctx, void *arg, float x1, float y1, float x3, float y3)
{
	segmenter_data_t *sd = (segmenter_data_t *)arg;

	fz_curvetoy(ctx, sd->segment, x1, y1, x3, y3);
}

static void
cull_segmenter_rectto(fz_context *ctx, void *arg, float x1, float y1, float x2, float y2)
{
	segmenter_data_t *sd = (segmenter_data_t *)arg;

	end_segment(ctx, sd);
	sd->segment = fz_new_path(ctx);
	fz_rectto(ctx, sd->segment, x1, y1, x2, y2);
}

static int
cull_path(fz_context *ctx, pdf_sanitize_processor *p, int type, int flush)
{
	segmenter_data_t sd = { 0 };
	int removed = p->options->removed;
	static const fz_path_walker segmenter = {
		cull_segmenter_moveto,
		cull_segmenter_lineto,
		cull_segmenter_curveto,
		cull_segmenter_closepath,
		NULL /* quad */,
		cull_segmenter_curvetov,
		cull_segmenter_curvetoy,
		cull_segmenter_rectto
	};

	if (p->options->culler == NULL)
	{
		filter_flush(ctx, p, flush | FLUSH_OP);
		fz_walk_path(ctx, p->path, &cull_replay_walker, p);

		if (p->gstate->clip_op != NO_CLIP_OP)
		{
			fz_rect r;

			/* ctm has always been flushed by now. */
			r = fz_bound_path(ctx, p->path, NULL, p->gstate->sent.ctm);
			p->gstate->clip_rect = fz_intersect_rect(p->gstate->clip_rect, r);
			if (p->gstate->clip_op == CLIP_W)
			{
				if (p->super.chain->op_W)
					p->super.chain->op_W(ctx, p->super.chain);
			}
			else
			{
				if (p->super.chain->op_Wstar)
					p->super.chain->op_Wstar(ctx, p->super.chain);
			}
			p->gstate->clip_op = NO_CLIP_OP;
		}

		fz_drop_path(ctx, p->path);
		p->path = NULL;
		p->path = fz_new_path(ctx);
		return 0;
	}

	sd.ctm = fz_concat(p->gstate->pending.ctm, p->gstate->sent.ctm);
	sd.ctm = fz_concat(sd.ctm, p->transform);

	if (type == FZ_CULL_PATH_STROKE || type == FZ_CULL_PATH_FILL_STROKE)
	{
		sd.sstate = fz_new_stroke_state(ctx);
		sd.sstate->start_cap = p->gstate->pending.stroke.linecap;
		sd.sstate->dash_cap = p->gstate->pending.stroke.linecap;
		sd.sstate->end_cap = p->gstate->pending.stroke.linecap;
		sd.sstate->linejoin = p->gstate->pending.stroke.linejoin;
		sd.sstate->linewidth = p->gstate->pending.stroke.linewidth;
		sd.sstate->miterlimit = p->gstate->pending.stroke.miterlimit;
		/* Ignore dash for now. */
	}

	p->painted = fz_intersect_rect(fz_bound_path(ctx, p->path, sd.sstate, sd.ctm), fz_transform_rect(p->gstate->clip_rect, p->transform));
	sd.p = p;
	sd.segment = NULL;
	sd.type = type;
	if (p->gstate->clip_op != NO_CLIP_OP)
		sd.type += FZ_CULL_CLIP_PATH_FILL - FZ_CULL_PATH_FILL;
	sd.flush = flush | FLUSH_OP;
	fz_try(ctx)
	{
		fz_walk_path(ctx, p->path, &segmenter, &sd);
		end_segment(ctx, &sd);
	}
	fz_always(ctx)
	{
		fz_drop_path(ctx, sd.segment);
		fz_drop_stroke_state(ctx, sd.sstate);
		p->painted = fz_infinite_rect;
	}
	fz_catch(ctx)
		fz_rethrow(ctx);

	forget_tags_if_removed(ctx, p, removed);

	if (sd.any_sent == 0 && p->gstate->clip_op != NO_CLIP_OP && p->options->removed != removed)
	{
		/* Cove: what the removed shape cropped lay inside it, so it goes
		 * too, and the shape after it does not crop in its place. */
		p->gstate->clip_rect = fz_empty_rect;
		p->gstate->clip_removed = 1;
		p->gstate->clip_op = NO_CLIP_OP;
	}
	if (sd.any_sent != 0 && p->gstate->clip_op != NO_CLIP_OP)
	{
		fz_rect r;

		/* ctm has always been flushed by now. */
		r = fz_bound_path(ctx, p->path, NULL, p->gstate->sent.ctm);
		p->gstate->clip_rect = fz_intersect_rect(p->gstate->clip_rect, r);
		if (p->gstate->clip_op == CLIP_W)
		{
			if (p->super.chain->op_W)
				p->super.chain->op_W(ctx, p->super.chain);
		}
		else
		{
			if (p->super.chain->op_Wstar)
				p->super.chain->op_Wstar(ctx, p->super.chain);
		}
		p->gstate->clip_op = NO_CLIP_OP;
	}

	fz_drop_path(ctx, p->path);
	p->path = NULL;
	p->path = fz_new_path(ctx);

	/* If none were sent, we can skip this path. */
	return (sd.any_sent == 0);
}

static void
pdf_filter_S(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_STROKE, FLUSH_STROKE))
		return;

	if (p->super.chain->op_S)
		p->super.chain->op_S(ctx, p->super.chain);
}

static void
pdf_filter_s(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_STROKE, FLUSH_STROKE))
		return;

	if (p->super.chain->op_s)
		p->super.chain->op_s(ctx, p->super.chain);
}

static void
pdf_filter_F(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_FILL, FLUSH_FILL))
		return;

	if (p->super.chain->op_F)
		p->super.chain->op_F(ctx, p->super.chain);
}

static void
pdf_filter_f(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_FILL, FLUSH_FILL))
		return;

	if (p->super.chain->op_f)
		p->super.chain->op_f(ctx, p->super.chain);
}

static void
pdf_filter_fstar(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_FILL, FLUSH_FILL))
		return;

	if (p->super.chain->op_fstar)
		p->super.chain->op_fstar(ctx, p->super.chain);
}

static void
pdf_filter_B(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_FILL_STROKE, FLUSH_ALL))
		return;

	if (p->super.chain->op_B)
		p->super.chain->op_B(ctx, p->super.chain);
}

static void
pdf_filter_Bstar(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_FILL_STROKE, FLUSH_ALL))
		return;

	if (p->super.chain->op_Bstar)
		p->super.chain->op_Bstar(ctx, p->super.chain);
}

static void
pdf_filter_b(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_FILL_STROKE, FLUSH_ALL))
		return;

	if (p->super.chain->op_b)
		p->super.chain->op_b(ctx, p->super.chain);
}

static void
pdf_filter_bstar(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_FILL_STROKE, FLUSH_ALL))
		return;

	if (p->super.chain->op_bstar)
		p->super.chain->op_bstar(ctx, p->super.chain);
}

static void
pdf_filter_n(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	if (cull_path(ctx, p, FZ_CULL_PATH_DROP, FLUSH_NO_COLOR))
		return;

	if (p->super.chain->op_n)
		p->super.chain->op_n(ctx, p->super.chain);
}

/* clipping paths */

static void
pdf_filter_W(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	/* This operator does nothing when it is seen. It just affects the
	 * behaviour of the subsequent path drawing operation. */
	p->gstate->clip_op = CLIP_W;
}

static void
pdf_filter_Wstar(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	/* This operator does nothing when it is seen. It just affects the
	 * behaviour of the subsequent path drawing operation. */
	p->gstate->clip_op = CLIP_Wstar;
}

/* text objects */

static void
pdf_filter_BT(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, 0);
	p->tos.tm = fz_identity;
	p->tos.tlm = fz_identity;
	p->BT_pending = 1;
	p->text_sent = 0;
	p->text_removed = 0;
	p->Td_pending = 0;
	p->Td_value.x = p->Td_value.y = 0;
	p->Tm_adjust = 0;
}

static void
pdf_filter_ET(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	if (p->in_BT)
	{
		filter_flush(ctx, p, FLUSH_OP);
		if (p->super.chain->op_ET)
			p->super.chain->op_ET(ctx, p->super.chain);
		p->in_BT = 0;
	}
	if ((p->gstate->pending.text.render & 4) && p->text_removed && !p->text_sent)
	{
		/* We've just had an empty (or non-marking) BT/ET, where clipping is
		 * enabled, and previously it was non-empty. This means we've changed
		 * it from a finite clip path, to something that doesn't change the
		 * clip path at all. We actually want it to be an empty clip path,
		 * but we can't easily achieve that. So we have to do the clipping
		 * ourselves. */
		p->gstate->clip_rect = fz_empty_rect;
	}
	p->BT_pending = 0;
	if (p->options->after_text_object)
	{
		fz_matrix ctm;
		ctm = fz_concat(p->gstate->pending.ctm, p->gstate->sent.ctm);
		ctm = fz_concat(ctm, p->transform);
		if (p->super.chain->op_q)
			p->super.chain->op_q(ctx, p->super.chain);
		p->options->after_text_object(ctx, p->options->opaque, p->doc, p->super.chain, ctm);
		if (p->super.chain->op_Q)
			p->super.chain->op_Q(ctx, p->super.chain);
	}
}

static void
pdf_filter_Q(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	/* Cove: readers ignore a Q too many. The filter's own q is not for it. */
	if (p->own_q == 0)
		return;
	p->own_q--;

	filter_flush(ctx, p, FLUSH_TEXT);
	if (p->in_BT)
		pdf_filter_ET(ctx, proc);
	filter_pop(ctx, p);
}

/* text state */

static void
pdf_filter_Tc(fz_context *ctx, pdf_processor *proc, float charspace)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	p->gstate->pending.text.char_space = charspace;
}

static void
pdf_filter_Tw(fz_context *ctx, pdf_processor *proc, float wordspace)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	p->gstate->pending.text.word_space = wordspace;
}

static void
pdf_filter_Tz(fz_context *ctx, pdf_processor *proc, float scale)
{
	/* scale is as written in the file. It is 100 times smaller
	 * in the gstate. */
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	p->gstate->pending.text.scale = scale / 100;
}

static void
pdf_filter_TL(fz_context *ctx, pdf_processor *proc, float leading)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	p->gstate->pending.text.leading = leading;
}

static void
pdf_filter_Tf(fz_context *ctx, pdf_processor *proc, const char *name, pdf_font_desc *font, float size)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	fz_drop_string(ctx, p->gstate->pending.text.fontname);
	p->gstate->pending.text.fontname = NULL;
	p->gstate->pending.text.fontname = name ? fz_new_string(ctx, name) : NULL;
	pdf_drop_font(ctx, p->gstate->pending.text.font);
	p->gstate->pending.text.font = pdf_keep_font(ctx, font);
	p->gstate->pending.text.size = size;
	p->gstate->font_from = p;
}

static void
pdf_filter_Tr(fz_context *ctx, pdf_processor *proc, int render)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	p->gstate->pending.text.render = render;
}

static void
pdf_filter_Ts(fz_context *ctx, pdf_processor *proc, float rise)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	p->gstate->pending.text.rise = rise;
}

/* text positioning */

static void
pdf_filter_Td(fz_context *ctx, pdf_processor *proc, float tx, float ty)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	p->Tm_adjust = 0;
	pdf_tos_translate(&p->tos, tx, ty);
	if (p->Tm_pending)
		return; /* Exit, just with Tm_pending */
	if (p->Td_pending)
		tx += p->Td_value.x, ty += p->Td_value.y;
	p->Td_value.x = tx;
	p->Td_value.y = ty;
	p->Td_pending = 1;
}

static void
pdf_filter_TD(fz_context *ctx, pdf_processor *proc, float tx, float ty)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	p->gstate->pending.text.leading = -ty;
	pdf_filter_Td(ctx, proc, tx, ty);
}

static void
pdf_filter_Tm(fz_context *ctx, pdf_processor *proc, float a, float b, float c, float d, float e, float f)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	pdf_tos_set_matrix(&p->tos, a, b, c, d, e, f);
	p->Tm_pending = 1;
	p->Td_pending = 0;
	p->Tm_adjust = 0;
}

static void
pdf_filter_Tstar(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	p->Tm_adjust = 0;
	filter_flush(ctx, p, FLUSH_ALL);
	pdf_tos_newline(&p->tos, p->gstate->pending.text.leading);
	/* If Tm_pending, then just adjusting the matrix (as
	 * pdf_tos_newline has done) is enough. Otherwise we
	 * need to actually call the operator. */
	if (!p->Tm_pending && p->super.chain->op_Tstar)
		p->super.chain->op_Tstar(ctx, p->super.chain);
}

/* text showing */

/* Cove: readers also show text outside of BT and ET, from where the last text
 * ended. It gets a block of its own, which its place and font are written in. */
static void
filter_show(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *array, char *str, size_t len)
{
	int loose = !p->BT_pending && !p->in_BT;
	fz_matrix line = p->tos.tlm;

	if (loose)
	{
		p->tos.tlm = p->tos.tm;
		p->BT_pending = p->Tm_pending = 1;
		p->text_sent = p->text_removed = p->Td_pending = 0;
		p->Tm_adjust = 0;
	}
	if (array)
		filter_show_text(ctx, p, array);
	else
		filter_show_string(ctx, p, (unsigned char *)str, len);
	if (loose)
	{
		pdf_filter_ET(ctx, &p->super);
		p->tos.tlm = line;
	}
}

static void
pdf_filter_TJ(fz_context *ctx, pdf_processor *proc, pdf_obj *array)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	filter_show(ctx, p, array, NULL, 0);
}

static void
pdf_filter_Tj(fz_context *ctx, pdf_processor *proc, char *str, size_t len)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	filter_show(ctx, p, NULL, str, len);
}

static void
pdf_filter_squote(fz_context *ctx, pdf_processor *proc, char *str, size_t len)
{
	/* Note, we convert all T' operators to (maybe) a T* and a Tj */
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	/* need to flush text state and clear adjustment before we emit a newline */
	p->Tm_adjust = 0;
	filter_flush(ctx, p, FLUSH_ALL);

	pdf_tos_newline(&p->tos, p->gstate->pending.text.leading);
	/* If Tm_pending, then just adjusting the matrix (as
	 * pdf_tos_newline has done) is enough. Otherwise we
	 * need to do it manually. */
	if (!p->Tm_pending && p->super.chain->op_Tstar)
		p->super.chain->op_Tstar(ctx, p->super.chain);
	filter_show(ctx, p, NULL, str, len);
}

static void
pdf_filter_dquote(fz_context *ctx, pdf_processor *proc, float aw, float ac, char *str, size_t len)
{
	/* Note, we convert all T" operators to (maybe) a T*,
	 * (maybe) Tc, (maybe) Tw and a Tj. */
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	/* need to flush text state and clear adjustment before we emit a newline */
	p->Tm_adjust = 0;
	filter_flush(ctx, p, FLUSH_ALL);

	p->gstate->pending.text.word_space = aw;
	p->gstate->pending.text.char_space = ac;
	pdf_tos_newline(&p->tos, p->gstate->pending.text.leading);
	/* If Tm_pending, then just adjusting the matrix (as
	 * pdf_tos_newline has done) is enough. Otherwise we
	 * need to do it manually. */
	if (!p->Tm_pending && p->super.chain->op_Tstar)
		p->super.chain->op_Tstar(ctx, p->super.chain);
	filter_show(ctx, p, NULL, str, len);
}

/* type 3 fonts */

static void
pdf_filter_d0(fz_context *ctx, pdf_processor *proc, float wx, float wy)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_d0)
		p->super.chain->op_d0(ctx, p->super.chain, wx, wy);
}

static void
pdf_filter_d1(fz_context *ctx, pdf_processor *proc, float wx, float wy, float llx, float lly, float urx, float ury)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_d1)
		p->super.chain->op_d1(ctx, p->super.chain, wx, wy, llx, lly, urx, ury);
}

/* color */

/* Cove: the kind of color space decides, as pdf_set_colorspace does. The name
 * is most often one that the page gave it. */
static void
set_default_cs_values(fz_context *ctx, pdf_filter_gstate_sc *sc, fz_colorspace *cs)
{
	int i, n = fz_colorspace_n(ctx, cs);
	float tint = pdf_is_tint_colorspace(ctx, cs);

	for (i = 0; i < n; ++i)
		sc->c[i] = tint;
	if (n == 4)
		sc->c[3] = 1;
	sc->pat = NULL;
	sc->shd = NULL;
	sc->name[0] = sc->shown[0] = 0;
	sc->n = n;
}

static void
pdf_filter_CS(fz_context *ctx, pdf_processor *proc, const char *name, fz_colorspace *cs)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_strlcpy(gstate->pending.CS.name, name, sizeof gstate->pending.CS.name);
	gstate->pending.CS.cs = cs;
	copy_resource(ctx, p, PDF_NAME(ColorSpace), name);
	set_default_cs_values(ctx, &gstate->pending.SC, cs);
}

static void
pdf_filter_cs(fz_context *ctx, pdf_processor *proc, const char *name, fz_colorspace *cs)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_strlcpy(gstate->pending.cs.name, name, sizeof gstate->pending.cs.name);
	gstate->pending.cs.cs = cs;
	copy_resource(ctx, p, PDF_NAME(ColorSpace), name);
	set_default_cs_values(ctx, &gstate->pending.sc, cs);
}

static void
pdf_filter_SC_pattern(fz_context *ctx, pdf_processor *proc, const char *name, pdf_pattern *pat, int n, float *color)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;
	int i;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_strlcpy(gstate->pending.SC.name, name, sizeof gstate->pending.SC.name);
	gstate->pending.SC.pat = pat;
	gstate->pending.SC.shd = NULL;
	gstate->pending.SC.n = n;
	for (i = 0; i < n; ++i)
		gstate->pending.SC.c[i] = color[i];
}

static void
pdf_filter_sc_pattern(fz_context *ctx, pdf_processor *proc, const char *name, pdf_pattern *pat, int n, float *color)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;
	int i;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_strlcpy(gstate->pending.sc.name, name, sizeof gstate->pending.sc.name);
	gstate->pending.sc.pat = pat;
	gstate->pending.sc.shd = NULL;
	gstate->pending.sc.n = n;
	for (i = 0; i < n; ++i)
		gstate->pending.sc.c[i] = color[i];
}

static void
pdf_filter_SC_shade(fz_context *ctx, pdf_processor *proc, const char *name, fz_shade *shade)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_strlcpy(gstate->pending.SC.name, name, sizeof gstate->pending.SC.name);
	gstate->pending.SC.pat = NULL;
	gstate->pending.SC.shd = shade;
	gstate->pending.SC.n = 0;
}

static void
pdf_filter_sc_shade(fz_context *ctx, pdf_processor *proc, const char *name, fz_shade *shade)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	fz_strlcpy(gstate->pending.sc.name, name, sizeof gstate->pending.sc.name);
	gstate->pending.sc.pat = NULL;
	gstate->pending.sc.shd = shade;
	gstate->pending.sc.n = 0;
}

static void
pdf_filter_SC_color(fz_context *ctx, pdf_processor *proc, int n, float *color)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;
	int i;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	gstate->pending.SC.name[0] = gstate->pending.SC.shown[0] = 0;
	gstate->pending.SC.pat = NULL;
	gstate->pending.SC.shd = NULL;
	gstate->pending.SC.n = n;
	for (i = 0; i < n; ++i)
		gstate->pending.SC.c[i] = color[i];
}

static void
pdf_filter_sc_color(fz_context *ctx, pdf_processor *proc, int n, float *color)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gstate = p->gstate;
	int i;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	gstate->pending.sc.name[0] = gstate->pending.sc.shown[0] = 0;
	gstate->pending.sc.pat = NULL;
	gstate->pending.sc.shd = NULL;
	gstate->pending.sc.n = n;
	for (i = 0; i < n; ++i)
		gstate->pending.sc.c[i] = color[i];
}

static void
pdf_filter_G(fz_context *ctx, pdf_processor *proc, float g)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	float color[1] = { g };

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	pdf_filter_CS(ctx, proc, "DeviceGray", fz_device_gray(ctx));
	pdf_filter_SC_color(ctx, proc, 1, color);
}

static void
pdf_filter_g(fz_context *ctx, pdf_processor *proc, float g)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	float color[1] = { g };

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	pdf_filter_cs(ctx, proc, "DeviceGray", fz_device_gray(ctx));
	pdf_filter_sc_color(ctx, proc, 1, color);
}

static void
pdf_filter_RG(fz_context *ctx, pdf_processor *proc, float r, float g, float b)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	float color[3] = { r, g, b };

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	pdf_filter_CS(ctx, proc, "DeviceRGB", fz_device_rgb(ctx));
	pdf_filter_SC_color(ctx, proc, 3, color);
}

static void
pdf_filter_rg(fz_context *ctx, pdf_processor *proc, float r, float g, float b)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	float color[3] = { r, g, b };

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	pdf_filter_cs(ctx, proc, "DeviceRGB", fz_device_rgb(ctx));
	pdf_filter_sc_color(ctx, proc, 3, color);
}

static void
pdf_filter_K(fz_context *ctx, pdf_processor *proc, float c, float m, float y, float k)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	float color[4] = { c, m, y, k };

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	pdf_filter_CS(ctx, proc, "DeviceCMYK", fz_device_cmyk(ctx));
	pdf_filter_SC_color(ctx, proc, 4, color);
}

static void
pdf_filter_k(fz_context *ctx, pdf_processor *proc, float c, float m, float y, float k)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	float color[4] = { c, m, y, k };

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	pdf_filter_cs(ctx, proc, "DeviceCMYK", fz_device_cmyk(ctx));
	pdf_filter_sc_color(ctx, proc, 4, color);
}

/* shadings, images, xobjects */

static void
pdf_filter_BI(fz_context *ctx, pdf_processor *proc, fz_image *image, const char *colorspace)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (p->options->culler)
	{
		fz_matrix ctm = fz_concat(p->gstate->pending.ctm, p->gstate->sent.ctm);
		fz_rect r = { 0, 0, 1, 1 };
		ctm = fz_concat(ctm, p->transform);
		r = fz_transform_rect(r, ctm);

		if (p->options->culler(ctx, p->options->opaque, r, FZ_CULL_IMAGE))
			return;
	}

	filter_flush(ctx, p, image->imagemask ? FLUSH_ALL : FLUSH_NO_COLOR);
	if (p->super.chain->op_BI)
	{
		if (p->options->image_filter)
		{
			fz_matrix ctm = fz_concat(p->gstate->sent.ctm, p->transform);
			fz_image *original = image;
			int removed = p->options->removed;
			image = p->options->image_filter(ctx, p->options->opaque, ctm, "<inline>", image, p->gstate->clip_rect);
			p->options->removed += image != original;
			forget_tags_if_removed(ctx, p, removed);
			if (image)
			{
				/* Cove: a changed one may have other colors than its name says. */
				if (image->colorspace != original->colorspace)
					colorspace = NULL;
				fz_try(ctx)
				{
					copy_resource(ctx, p, PDF_NAME(ColorSpace), colorspace);
					p->super.chain->op_BI(ctx, p->super.chain, image, colorspace);
				}
				fz_always(ctx)
					fz_drop_image(ctx, image);
				fz_catch(ctx)
					fz_rethrow(ctx);
			}
		}
		else
		{
			copy_resource(ctx, p, PDF_NAME(ColorSpace), colorspace);
			p->super.chain->op_BI(ctx, p->super.chain, image, colorspace);
		}
	}
}

static void
pdf_filter_sh(fz_context *ctx, pdf_processor *proc, const char *name, fz_shade *shade)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (clipped_away(ctx, p))
		return;

	if (p->options->culler)
	{
		fz_matrix ctm = fz_concat(p->gstate->pending.ctm, p->gstate->sent.ctm);
		fz_rect r = { 0, 0, 1, 1 };
		ctm = fz_concat(ctm, p->transform);
		fz_bound_shade(ctx, shade, ctm);
		r = fz_transform_rect(r, ctm);

		if (p->options->culler(ctx, p->options->opaque, r, FZ_CULL_SHADING))
			return;
	}

	filter_flush(ctx, p, FLUSH_NO_COLOR);
	if (p->super.chain->op_sh)
		p->super.chain->op_sh(ctx, p->super.chain, name, shade);
	copy_resource(ctx, p, PDF_NAME(Shading), name);
}

static void
record_image_call(fz_context *ctx, pdf_sanitize_processor *p, const char *name, const char *result)
{
	if (p->image_calls)
	{
		pdf_array_push_name(ctx, p->image_calls, name);
		pdf_array_push_name(ctx, p->image_calls, result);
	}
}

static void
pdf_filter_Do_image(fz_context *ctx, pdf_processor *proc, const char *name, fz_image *image)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	fz_image *new_image;

	if (clipped_away(ctx, p))
		return;

	if (p->options->culler)
	{
		fz_matrix ctm = fz_concat(p->gstate->pending.ctm, p->gstate->sent.ctm);
		fz_rect r = { 0, 0, 1, 1 };
		ctm = fz_concat(ctm, p->transform);
		r = fz_transform_rect(r, ctm);

		if (p->options->culler(ctx, p->options->opaque, r, FZ_CULL_IMAGE))
			return;
	}

	filter_flush(ctx, p, image && !image->imagemask ? FLUSH_NO_COLOR : FLUSH_ALL);
	if (p->super.chain->op_Do_image)
	{
		if (p->options->image_filter)
		{
			fz_matrix ctm = fz_concat(p->gstate->sent.ctm, p->transform);
			int removed = p->options->removed;
			new_image = p->options->image_filter(ctx, p->options->opaque, ctm, name, image, p->gstate->clip_rect);
			p->options->removed += new_image != image;
			forget_tags_if_removed(ctx, p, removed);
		}
		else
		{
			new_image = image;
		}

		if (new_image == image)
		{
			/* As for an inline image, an unchanged one comes back kept. We
			 * still have the caller's own, so let the filter's go. */
			if (p->options->image_filter)
				fz_drop_image(ctx, new_image);
			if (p->global_options->instance_forms)
			{
				/* Make up a unique name when instancing forms so we don't accidentally clash. */
				char buf[40];
				pdf_obj *obj = pdf_lookup_resource(ctx, proc->rstack, PDF_NAME(XObject), name);
				create_resource_name(ctx, p, PDF_NAME(XObject), "Im", buf, sizeof buf);
				add_resource(ctx, p, PDF_NAME(XObject), buf, obj);
				record_image_call(ctx, p, name, buf);
				p->super.chain->op_Do_image(ctx, p->super.chain, buf, image);
			}
			else
			{
				copy_resource(ctx, p, PDF_NAME(XObject), name);
				p->super.chain->op_Do_image(ctx, p->super.chain, name, image);
			}
		}
		else if (new_image != NULL)
		{
			pdf_obj *obj = NULL;
			fz_var(obj);
			fz_try(ctx)
			{
				char buf[40];
				create_resource_name(ctx, p, PDF_NAME(XObject), "Im", buf, sizeof buf);
				obj = pdf_add_image(ctx, p->doc, new_image);
				/* A substituted pixmap must keep the original sampling rule at high zoom. */
				if (new_image->interpolate)
					pdf_dict_put_bool(ctx, obj, PDF_NAME(Interpolate), 1);
				if (new_image->mask && new_image->mask->interpolate)
				{
					pdf_obj *smask = pdf_dict_get(ctx, obj, PDF_NAME(SMask));
					if (pdf_is_dict(ctx, smask))
						pdf_dict_put_bool(ctx, smask, PDF_NAME(Interpolate), 1);
				}
				add_resource(ctx, p, PDF_NAME(XObject), buf, obj);
				record_image_call(ctx, p, name, buf);
				p->super.chain->op_Do_image(ctx, p->super.chain, buf, new_image);
			}
			fz_always(ctx)
			{
				pdf_drop_obj(ctx, obj);
				fz_drop_image(ctx, new_image);
			}
			fz_catch(ctx)
				fz_rethrow(ctx);
		}
	}
}

static void
pdf_filter_Do_form(fz_context *ctx, pdf_processor *proc, const char *name, pdf_obj *xobj)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	fz_matrix transform;

	if (clipped_away(ctx, p))
		return;

	filter_flush(ctx, p, FLUSH_ALL | FLUSH_TEXT_STATE);

	if (p->global_options->instance_forms)
	{
		/* Copy an instance of the form with a new unique name. */
		pdf_obj *new_xobj;
		char buf[40];
		int removed = p->options->removed;
		create_resource_name(ctx, p, PDF_NAME(XObject), "Fm", buf, sizeof buf);
		transform = fz_concat(p->gstate->sent.ctm, p->transform);
		/* Cove: what a form's own list lacks it takes by its original name from
		 * those around it, as when it is drawn. The new list has no such names. */
		new_xobj = pdf_filter_xobject_instance(ctx, xobj, proc,
			transform, p->global_options, p->form_ancestors);
		if (!new_xobj)
			return;
		fz_try(ctx)
		{
			forget_tags_if_removed(ctx, p, removed);
			add_resource(ctx, p, PDF_NAME(XObject), buf, new_xobj);
			record_image_call(ctx, p, name, buf);
			if (p->super.chain->op_Do_form)
				p->super.chain->op_Do_form(ctx, p->super.chain, buf, new_xobj);
		}
		fz_always(ctx)
			pdf_drop_obj(ctx, new_xobj);
		fz_catch(ctx)
			fz_rethrow(ctx);
	}
	else
	{
		copy_resource(ctx, p, PDF_NAME(XObject), name);
		if (p->super.chain->op_Do_form)
			p->super.chain->op_Do_form(ctx, p->super.chain, name, xobj);
	}
}

/* marked content */

static void
pdf_filter_MP(fz_context *ctx, pdf_processor *proc, const char *tag)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_MP)
		p->super.chain->op_MP(ctx, p->super.chain, tag);
}

static void
pdf_filter_DP(fz_context *ctx, pdf_processor *proc, const char *tag, pdf_obj *raw, pdf_obj *cooked)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	if (fz_is_empty_rect(p->gstate->clip_rect))
		return;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_DP)
		p->super.chain->op_DP(ctx, p->super.chain, tag, raw, cooked);
}

static void
pdf_filter_BMC(fz_context *ctx, pdf_processor *proc, const char *tag)
{
	/* Create a tag, and push it onto pending_tags. If it gets
	 * flushed to the stream, it'll be moved from there onto
	 * current_tags. */
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	tag_record *bmc = fz_malloc_struct(ctx, tag_record);

	fz_try(ctx)
		bmc->tag = fz_strdup(ctx, tag);
	fz_catch(ctx)
	{
		fz_free(ctx, bmc);
		fz_rethrow(ctx);
	}
	bmc->prev = p->pending_tags;
	p->pending_tags = bmc;
}

static void
pdf_filter_BDC(fz_context *ctx, pdf_processor *proc, const char *tag, pdf_obj *raw, pdf_obj *cooked)
{
	/* Create a tag, and push it onto pending_tags. If it gets
	 * flushed to the stream, it'll be moved from there onto
	 * current_tags. */
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	tag_record *bdc = fz_malloc_struct(ctx, tag_record);
	pdf_obj *mcid;
	pdf_obj *str;

	fz_try(ctx)
	{
		bdc->bdc = 1;
		bdc->tag = fz_strdup(ctx, tag);
		/* Cove: this goes out with the first letter kept, before we know
		 * whether a later one is removed. While letters are being removed
		 * it cannot carry its own copy of the words. */
		if (p->options->text_filter && (pdf_dict_get(ctx, cooked, PDF_NAME(ActualText)) ||
			pdf_dict_get(ctx, cooked, PDF_NAME(Alt)) || pdf_dict_get(ctx, cooked, PDF_NAME(E))))
		{
			bdc->raw = pdf_copy_dict(ctx, cooked);
			pdf_dict_del(ctx, bdc->raw, PDF_NAME(ActualText));
			pdf_dict_del(ctx, bdc->raw, PDF_NAME(Alt));
			pdf_dict_del(ctx, bdc->raw, PDF_NAME(E));
		}
		else
			bdc->raw = pdf_keep_obj(ctx, raw);
		bdc->cooked = pdf_keep_obj(ctx, bdc->raw);
	}
	fz_catch(ctx)
	{
		fz_free(ctx, bdc->tag);
		pdf_drop_obj(ctx, bdc->raw);
		pdf_drop_obj(ctx, bdc->cooked);
		fz_free(ctx, bdc);
		fz_rethrow(ctx);
	}
	bdc->prev = p->pending_tags;
	p->pending_tags = bdc;

	/* Look to see if this has an mcid object */
	mcid = pdf_dict_get(ctx, cooked, PDF_NAME(MCID));
	if (!pdf_is_number(ctx, mcid))
		return;
	bdc->mcid_num = pdf_to_int(ctx, mcid);
	bdc->mcid_obj = pdf_keep_obj(ctx, pdf_lookup_mcid_in_mcids(ctx, bdc->mcid_num, p->structarray));
	str = pdf_dict_get(ctx, bdc->mcid_obj, PDF_NAME(Alt));
	if (str)
		bdc->alt.utf8 = pdf_new_utf8_from_pdf_string_obj(ctx, str);
	str = pdf_dict_get(ctx, bdc->mcid_obj, PDF_NAME(ActualText));
	if (str)
		bdc->actualtext.utf8 = pdf_new_utf8_from_pdf_string_obj(ctx, str);
}

/* Bin the topmost (most recent) tag from a tag list. */
static void
pop_tag(fz_context *ctx, pdf_sanitize_processor *p, tag_record **tags)
{
	tag_record *tag = *tags;

	if (tag == NULL)
		return;
	*tags = tag->prev;
	fz_free(ctx, tag->tag);
	if (tag->bdc)
	{
		pdf_drop_obj(ctx, tag->raw);
		pdf_drop_obj(ctx, tag->cooked);
	}
	fz_free(ctx, tag->alt.utf8);
	fz_free(ctx, tag->actualtext.utf8);
	pdf_drop_obj(ctx, tag->mcid_obj);
	fz_free(ctx, tag);
}

static void
pdf_filter_EMC(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	/* If we have any pending tags, pop one of those. If not,
	 * pop one of the current ones, and pass the EMC on. */
	if (p->pending_tags != NULL)
	{
		/* Cove: a tag still pending here may have lost all its words. */
		update_mcid(ctx, p->pending_tags);
		pop_tag(ctx, p, &p->pending_tags);
	}
	else if (p->current_tags)
	{
		update_mcid(ctx, p->current_tags);
		copy_resource(ctx, p, PDF_NAME(Properties), pdf_to_name(ctx, p->current_tags->raw));
		pop_tag(ctx, p, &p->current_tags);
		if (p->super.chain->op_EMC)
			p->super.chain->op_EMC(ctx, p->super.chain);
	}
}

/* compatibility */

static void
pdf_filter_BX(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_BX)
		p->super.chain->op_BX(ctx, p->super.chain);
}

static void
pdf_filter_EX(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	filter_flush(ctx, p, FLUSH_OP);
	if (p->super.chain->op_EX)
		p->super.chain->op_EX(ctx, p->super.chain);
}

static void
pdf_filter_END(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_flush(ctx, p, FLUSH_TEXT);
	if (p->super.chain->op_END)
		p->super.chain->op_END(ctx, p->super.chain);
}

static void
pdf_close_sanitize_processor(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	tag_record *tr;

	/* Cove: tags the content never closed. */
	for (tr = p->pending_tags; tr != NULL; tr = tr->prev)
		update_mcid(ctx, tr);
	for (tr = p->current_tags; tr != NULL; tr = tr->prev)
		update_mcid(ctx, tr);
	while (!filter_pop(ctx, p))
	{
		/* Nothing to do in the loop, all work done above */
	}
	pdf_close_processor(ctx, p->super.chain);
}

static void
pdf_drop_sanitize_processor(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;
	filter_gstate *gs = p->gstate;

	while (gs)
	{
		filter_gstate *next = gs->next;
		pdf_drop_font(ctx, gs->pending.text.font);
		fz_drop_string(ctx, gs->pending.text.fontname);
		pdf_drop_font(ctx, gs->sent.text.font);
		fz_drop_string(ctx, gs->sent.text.fontname);
		fz_free(ctx, gs);
		gs = next;
	}

	while (p->new_rstack)
	{
		pdf_resource_stack *stk = p->new_rstack;
		p->new_rstack = stk->next;
		pdf_drop_obj(ctx, stk->resources);
		fz_free(ctx, stk);
	}

	while (p->pending_tags)
		pop_tag(ctx, p, &p->pending_tags);
	while (p->current_tags)
		pop_tag(ctx, p, &p->current_tags);

	fz_drop_path(ctx, p->path);
	fz_drop_hash_table(ctx, p->letters);
	fz_drop_hash_table(ctx, p->copies);
	pdf_drop_obj(ctx, p->image_calls);
	pdf_drop_obj(ctx, p->mask_calls);
	pdf_drop_obj(ctx, p->structarray);
	pdf_drop_document(ctx, p->doc);
}

/* A glyph that only draws outlines cannot refer to an inherited object:
 * every PDF resource name starts with '/'. Keep all aliases on uncertainty
 * and bound the extra reading across the whole resource dictionary. */
static int
glyph_may_use_names(fz_context *ctx, pdf_obj *glyph, size_t *budget)
{
	fz_stream *stream = NULL;
	int keep = 1;
	size_t n;
	if (*budget < 256)
		return 1;
	*budget -= 256; /* also bound the number of very small glyph streams */
	fz_var(stream);
	fz_var(keep);
	fz_try(ctx)
	{
		stream = pdf_open_stream(ctx, glyph);
		while ((n = fz_available(ctx, stream, 4096)) != 0)
		{
			if (n > *budget || memchr(stream->rp, '/', n))
				break;
			*budget -= n;
			stream->rp += n;
		}
		keep = n != 0 || stream->error;
	}
	fz_always(ctx)
		fz_drop_stream(ctx, stream);
	fz_catch(ctx)
	{
		fz_rethrow_if(ctx, FZ_ERROR_TRYLATER);
		fz_rethrow_if(ctx, FZ_ERROR_SYSTEM);
		fz_report_error(ctx);
	}
	return keep;
}

static void
keep_inherited_image_names(fz_context *ctx, pdf_obj *res, pdf_obj *out)
{
	pdf_obj *fonts = pdf_dict_get(ctx, res, PDF_NAME(Font));
	pdf_obj *images = pdf_dict_get(ctx, res, PDF_NAME(XObject));
	size_t budget = 1024 * 1024;
	int i, n = pdf_dict_len(ctx, fonts);
	if (!pdf_is_dict(ctx, images))
		return;
	for (i = 0; i < n; ++i)
	{
		pdf_obj *font = pdf_dict_get_val(ctx, fonts, i);
		if (pdf_name_eq(ctx, pdf_dict_get(ctx, font, PDF_NAME(Subtype)), PDF_NAME(Type3)) &&
			!pdf_dict_get(ctx, font, PDF_NAME(Resources)))
		{
			pdf_obj *glyphs = pdf_dict_get(ctx, font, PDF_NAME(CharProcs));
			int j, count = pdf_dict_len(ctx, glyphs);
			for (j = 0; j < count; ++j)
				if (glyph_may_use_names(ctx, pdf_dict_get_val(ctx, glyphs, j), &budget))
				{
					/* Reserve names before assigning any to the edited draws. */
					pdf_dict_put_drop(ctx, out, PDF_NAME(XObject), pdf_copy_dict(ctx, images));
					return;
				}
		}
	}
}

static void
pdf_sanitize_push_resources(fz_context *ctx, pdf_processor *proc, pdf_obj *res)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)proc;
	pdf_resource_stack *stk = fz_malloc_struct(ctx, pdf_resource_stack);

	stk->next = p->new_rstack;
	p->new_rstack = stk;
	fz_try(ctx)
	{
		stk->resources = pdf_new_dict(ctx, p->doc, 1);
		if (p->image_calls)
			keep_inherited_image_names(ctx, res, stk->resources);
		pdf_processor_push_resources(ctx, p->super.chain, stk->resources);
	}
	fz_catch(ctx)
	{
		pdf_drop_obj(ctx, stk->resources);
		p->new_rstack = stk->next;
		fz_free(ctx, stk);
		fz_rethrow(ctx);
	}
}

static pdf_obj *
pdf_sanitize_pop_resources(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)proc;
	pdf_resource_stack *stk = p->new_rstack;

	p->new_rstack = stk->next;
	pdf_drop_obj(ctx, stk->resources);
	fz_free(ctx, stk);

	return pdf_processor_pop_resources(ctx, p->super.chain);
}

static void
pdf_reset_sanitize_processor(fz_context *ctx, pdf_processor *proc)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor*)proc;

	pdf_reset_processor(ctx, p->super.chain);
}

pdf_processor *
pdf_new_sanitize_filter(
	fz_context *ctx,
	pdf_document *doc,
	pdf_processor *chain,
	int structparents,
	fz_matrix transform,
	pdf_filter_options *options,
	void *sopts_)
{
	pdf_sanitize_processor *proc = pdf_new_processor(ctx, sizeof *proc);
	pdf_sanitize_filter_options *sopts = (pdf_sanitize_filter_options *)sopts_;

	proc->super.close_processor = pdf_close_sanitize_processor;
	proc->super.drop_processor = pdf_drop_sanitize_processor;
	proc->super.reset_processor = pdf_reset_sanitize_processor;

	proc->super.push_resources = pdf_sanitize_push_resources;
	proc->super.pop_resources = pdf_sanitize_pop_resources;

	/* general graphics state */
	proc->super.op_w = pdf_filter_w;
	proc->super.op_j = pdf_filter_j;
	proc->super.op_J = pdf_filter_J;
	proc->super.op_M = pdf_filter_M;
	proc->super.op_d = pdf_filter_d;
	proc->super.op_ri = pdf_filter_ri;
	proc->super.op_i = pdf_filter_i;
	proc->super.op_gs_begin = pdf_filter_gs_begin;
	proc->super.op_gs_end = pdf_filter_gs_end;

	/* transparency graphics state */
	proc->super.op_gs_BM = pdf_filter_gs_BM;
	proc->super.op_gs_CA = pdf_filter_gs_CA;
	proc->super.op_gs_ca = pdf_filter_gs_ca;
	proc->super.op_gs_SMask = pdf_filter_gs_SMask;

	/* special graphics state */
	proc->super.op_q = pdf_filter_q;
	proc->super.op_Q = pdf_filter_Q;
	proc->super.op_cm = pdf_filter_cm;

	/* path construction */
	proc->super.op_m = pdf_filter_m;
	proc->super.op_l = pdf_filter_l;
	proc->super.op_c = pdf_filter_c;
	proc->super.op_v = pdf_filter_v;
	proc->super.op_y = pdf_filter_y;
	proc->super.op_h = pdf_filter_h;
	proc->super.op_re = pdf_filter_re;

	/* path painting */
	proc->super.op_S = pdf_filter_S;
	proc->super.op_s = pdf_filter_s;
	proc->super.op_F = pdf_filter_F;
	proc->super.op_f = pdf_filter_f;
	proc->super.op_fstar = pdf_filter_fstar;
	proc->super.op_B = pdf_filter_B;
	proc->super.op_Bstar = pdf_filter_Bstar;
	proc->super.op_b = pdf_filter_b;
	proc->super.op_bstar = pdf_filter_bstar;
	proc->super.op_n = pdf_filter_n;

	/* clipping paths */
	proc->super.op_W = pdf_filter_W;
	proc->super.op_Wstar = pdf_filter_Wstar;

	/* text objects */
	proc->super.op_BT = pdf_filter_BT;
	proc->super.op_ET = pdf_filter_ET;

	/* text state */
	proc->super.op_Tc = pdf_filter_Tc;
	proc->super.op_Tw = pdf_filter_Tw;
	proc->super.op_Tz = pdf_filter_Tz;
	proc->super.op_TL = pdf_filter_TL;
	proc->super.op_Tf = pdf_filter_Tf;
	proc->super.op_Tr = pdf_filter_Tr;
	proc->super.op_Ts = pdf_filter_Ts;

	/* text positioning */
	proc->super.op_Td = pdf_filter_Td;
	proc->super.op_TD = pdf_filter_TD;
	proc->super.op_Tm = pdf_filter_Tm;
	proc->super.op_Tstar = pdf_filter_Tstar;

	/* text showing */
	proc->super.op_TJ = pdf_filter_TJ;
	proc->super.op_Tj = pdf_filter_Tj;
	proc->super.op_squote = pdf_filter_squote;
	proc->super.op_dquote = pdf_filter_dquote;

	/* type 3 fonts */
	proc->super.op_d0 = pdf_filter_d0;
	proc->super.op_d1 = pdf_filter_d1;

	/* color */
	proc->super.op_CS = pdf_filter_CS;
	proc->super.op_cs = pdf_filter_cs;
	proc->super.op_SC_color = pdf_filter_SC_color;
	proc->super.op_sc_color = pdf_filter_sc_color;
	proc->super.op_SC_pattern = pdf_filter_SC_pattern;
	proc->super.op_sc_pattern = pdf_filter_sc_pattern;
	proc->super.op_SC_shade = pdf_filter_SC_shade;
	proc->super.op_sc_shade = pdf_filter_sc_shade;

	proc->super.op_G = pdf_filter_G;
	proc->super.op_g = pdf_filter_g;
	proc->super.op_RG = pdf_filter_RG;
	proc->super.op_rg = pdf_filter_rg;
	proc->super.op_K = pdf_filter_K;
	proc->super.op_k = pdf_filter_k;

	/* shadings, images, xobjects */
	proc->super.op_BI = pdf_filter_BI;
	proc->super.op_sh = pdf_filter_sh;
	proc->super.op_Do_image = pdf_filter_Do_image;
	proc->super.op_Do_form = pdf_filter_Do_form;

	/* marked content */
	proc->super.op_MP = pdf_filter_MP;
	proc->super.op_DP = pdf_filter_DP;
	proc->super.op_BMC = pdf_filter_BMC;
	proc->super.op_BDC = pdf_filter_BDC;
	proc->super.op_EMC = pdf_filter_EMC;

	/* compatibility */
	proc->super.op_BX = pdf_filter_BX;
	proc->super.op_EX = pdf_filter_EX;

	/* extgstate */
	proc->super.op_gs_OP = pdf_filter_gs_OP;
	proc->super.op_gs_op = pdf_filter_gs_op;
	proc->super.op_gs_OPM = pdf_filter_gs_OPM;
	proc->super.op_gs_UseBlackPtComp = pdf_filter_gs_UseBlackPtComp;

	proc->super.op_END = pdf_filter_END;

	proc->doc = pdf_keep_document(ctx, doc);
	proc->structparents = structparents;
	if (structparents != -1)
		proc->structarray = pdf_keep_obj(ctx, pdf_lookup_number(ctx, pdf_dict_getp(ctx, pdf_trailer(ctx, doc), "Root/StructTreeRoot/ParentTree"), structparents));
	proc->super.chain = chain;
	proc->global_options = options;
	proc->options = sopts;
	proc->transform = transform;
	proc->path = NULL;
	proc->painted = fz_infinite_rect;

	fz_try(ctx)
	{
		proc->path = fz_new_path(ctx);
		proc->gstate = fz_malloc_struct(ctx, filter_gstate);
		/* Cove: text can be shown before the first BT, from the corner. */
		proc->tos.tm = fz_identity;
		proc->tos.tlm = fz_identity;
		proc->gstate->pending.ctm = fz_identity;
		proc->gstate->sent.ctm = fz_identity;
		proc->gstate->pending.text.scale = 1;
		proc->gstate->pending.text.size = -1;
		proc->gstate->pending.stroke.linewidth = 1;
		proc->gstate->pending.stroke.miterlimit = 10;
		proc->gstate->sent.text.scale = 1;
		proc->gstate->sent.text.size = -1;
		proc->gstate->sent.stroke.linewidth = 1;
		proc->gstate->sent.stroke.miterlimit = 10;
		proc->gstate->clip_rect = fz_infinite_rect;
		proc->gstate->clip_op = NO_CLIP_OP;
		proc->gstate->ca = 1;
		proc->gstate->CA = 1;
	}
	fz_catch(ctx)
	{
		pdf_drop_processor(ctx, (pdf_processor *) proc);
		fz_rethrow(ctx);
	}

	proc->super.requirements = proc->super.chain->requirements;

	return (pdf_processor*)proc;
}

/* Cove: the forms this content is inside of, so that a form that draws itself
 * is noticed. A form also starts with the font and lines of what draws it, all
 * written by then. Colors stay unknown: another list can call others the same. */
void
pdf_set_filter_caller(fz_context *ctx, pdf_processor *proc, pdf_cycle_list *cycle_up, pdf_processor *caller)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)proc;
	filter_gstate *from;

	p->form_ancestors = cycle_up;
	if (!caller)
		return;
	from = ((pdf_sanitize_processor *)caller)->gstate;
	p->gstate->pending.stroke = p->gstate->sent.stroke = from->sent.stroke;
	p->gstate->pending.text = from->sent.text;
	p->gstate->font_from = from->font_from;
	pdf_keep_font(ctx, p->gstate->pending.text.font);
	fz_keep_string(ctx, p->gstate->pending.text.fontname);
	text_state_is_sent(ctx, p->gstate);
}

/* Cove's image-only copy uses the same interpreter and instance selection as
 * the sanitizer. Its normal output is the fallback for inline or ambiguous
 * content. It must never be used to undo a redaction or a text/path filter. */
pdf_processor *
pdf_new_image_instance_filter(fz_context *ctx, pdf_document *doc, pdf_processor *chain,
	int structparents, fz_matrix transform, pdf_filter_options *options, void *opaque)
{
	pdf_sanitize_filter_options *s = opaque;
	pdf_processor *proc;
	if (!options->instance_forms || options->recurse || !s || !s->image_filter ||
		s->text_filter || s->after_text_object || s->culler)
		fz_throw(ctx, FZ_ERROR_ARGUMENT, "expected image substitutions only");
	proc = pdf_new_sanitize_filter(ctx, doc, chain, structparents, transform, options, s);
	fz_try(ctx)
	{
		((pdf_sanitize_processor *)proc)->image_calls = pdf_new_array(ctx, doc, 8);
		if (s->mask_group)
			((pdf_sanitize_processor *)proc)->mask_calls = pdf_new_array(ctx, doc, 8);
	}
	fz_catch(ctx)
	{
		pdf_drop_processor(ctx, proc);
		fz_rethrow(ctx);
	}
	return proc;
}

/* The next recorded call must be this one, in order. Point its name at the
 * private copy. */
static int
copy_renamed_operand(fz_context *ctx, fz_buffer *src, size_t *pos, size_t end,
	pdf_obj *calls, int *i, fz_buffer *dst)
{
	const char *name, *replacement;
	size_t len, start;
	if (!end || *i + 1 >= pdf_array_len(ctx, calls))
		return 0;
	name = pdf_array_get_name(ctx, calls, (*i)++);
	replacement = pdf_array_get_name(ctx, calls, (*i)++);
	len = strlen(name);
	if (end > src->len || end <= len)
		return 0;
	start = end - len - 1;
	if (start < *pos || src->data[start] != '/' || memcmp(src->data + start + 1, name, len))
		return 0;
	fz_append_data(ctx, dst, src->data + *pos, start - *pos);
	fz_append_byte(ctx, dst, '/');
	fz_append_string(ctx, dst, replacement);
	*pos = end;
	return 1;
}

/* Change only the operand of an actual Do, and of a gs that sets a soft mask
 * group. MuPDF's lexer skips comments and reads strings as one token. Require
 * every invocation to agree with the interpreter, in order, including
 * unselected uses of a shared resource. */
static int
copy_image_instructions(fz_context *ctx, fz_stream *stm, pdf_lexbuf *lex,
	fz_buffer *src, pdf_obj *res, pdf_obj *images, pdf_obj *masks, fz_buffer *dst)
{
	pdf_obj *states = pdf_dict_get(ctx, res, PDF_NAME(ExtGState));
	pdf_obj *state = NULL;
	int image = 0, mask = 0;
	size_t pos = 0, end = 0;
	for (;;)
	{
		pdf_token tok = pdf_lex(ctx, stm, lex);
		if (tok == PDF_TOK_EOF)
			break;
		if (tok == PDF_TOK_ERROR || tok == PDF_TOK_ENDSTREAM)
			return 0;
		if (tok == PDF_TOK_KEYWORD)
		{
			if (!strcmp(lex->scratch, "BI"))
				return 0;
			if (!strcmp(lex->scratch, "Do") &&
				!copy_renamed_operand(ctx, src, &pos, end, images, &image, dst))
				return 0;
			if (masks && !strcmp(lex->scratch, "gs") && soft_mask_group(ctx, state) &&
				!copy_renamed_operand(ctx, src, &pos, end, masks, &mask, dst))
				return 0;
		}
		end = tok == PDF_TOK_NAME ? (size_t)fz_tell(ctx, stm) : 0;
		state = end && masks ? pdf_dict_gets(ctx, states, lex->scratch) : NULL;
	}
	if (image != pdf_array_len(ctx, images) || mask != pdf_array_len(ctx, masks))
		return 0;
	if (pos < src->len)
		fz_append_data(ctx, dst, src->data + pos, src->len - pos);
	return 1;
}

/* The private soft masks join the page's other graphics states. */
static void
copy_mask_states(fz_context *ctx, pdf_sanitize_processor *p, pdf_obj *res, pdf_obj *made)
{
	pdf_obj *from = pdf_dict_get(ctx, made, PDF_NAME(ExtGState));
	pdf_obj *states = pdf_copy_dict(ctx, pdf_dict_get(ctx, res, PDF_NAME(ExtGState)));
	int i, count = pdf_array_len(ctx, p->mask_calls);
	fz_try(ctx)
	{
		for (i = 1; i < count; i += 2)
		{
			const char *name = pdf_array_get_name(ctx, p->mask_calls, i);
			pdf_dict_puts(ctx, states, name, pdf_dict_gets(ctx, from, name));
		}
		pdf_dict_put(ctx, res, PDF_NAME(ExtGState), states);
	}
	fz_always(ctx)
		pdf_drop_obj(ctx, states);
	fz_catch(ctx)
		fz_rethrow(ctx);
}

void
pdf_process_image_instances(fz_context *ctx, pdf_processor *proc, pdf_obj *contents,
	pdf_obj *res, fz_buffer **out_buf, pdf_obj **out_res)
{
	pdf_sanitize_processor *p = (pdf_sanitize_processor *)proc;
	fz_stream *input = NULL, *stm = NULL;
	fz_buffer *src = NULL, *dst = NULL;
	pdf_obj *copy = NULL;
	pdf_lexbuf lex;
	const size_t limit = 16 * 1024 * 1024;
	size_t n;

	pdf_process_contents(ctx, proc, p->doc, res, contents, NULL, out_res);
	pdf_close_processor(ctx, proc);
	if (!pdf_is_dict(ctx, res) || !p->image_calls)
		return;
	fz_var(input);
	fz_var(stm);
	fz_var(src);
	fz_var(dst);
	fz_var(copy);
	fz_var(lex);
	pdf_lexbuf_init(ctx, &lex, PDF_LEXBUF_SMALL);
	fz_try(ctx)
	{
		input = pdf_open_contents_stream(ctx, p->doc, contents);
		src = fz_new_buffer(ctx, 1024);
		/* Bound the extra memory even for a highly compressed stream. */
		while ((n = fz_available(ctx, input, 8192)) != 0 && n <= limit - src->len)
		{
			fz_append_data(ctx, src, input->rp, n);
			input->rp += n;
		}
		if (n == 0 && !input->error)
		{
			stm = fz_open_buffer(ctx, src);
			dst = fz_new_buffer(ctx, src->len);
			if (copy_image_instructions(ctx, stm, &lex, src, res, p->image_calls, p->mask_calls, dst))
			{
				/* Keep the original non-image resources. Use the interpreter's
				 * private XObject dictionary, so unused originals can be freed. */
				copy = pdf_copy_dict(ctx, res);
				if (pdf_array_len(ctx, p->image_calls))
					pdf_dict_put(ctx, copy, PDF_NAME(XObject), pdf_dict_get(ctx, *out_res, PDF_NAME(XObject)));
				if (pdf_array_len(ctx, p->mask_calls))
					copy_mask_states(ctx, p, copy, *out_res);
				fz_drop_buffer(ctx, *out_buf);
				*out_buf = fz_keep_buffer(ctx, dst);
				pdf_drop_obj(ctx, *out_res);
				*out_res = pdf_keep_obj(ctx, copy);
			}
		}
	}
	fz_always(ctx)
	{
		pdf_lexbuf_fin(ctx, &lex);
		pdf_drop_obj(ctx, copy);
		fz_drop_stream(ctx, stm);
		fz_drop_stream(ctx, input);
		fz_drop_buffer(ctx, dst);
		fz_drop_buffer(ctx, src);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
}
