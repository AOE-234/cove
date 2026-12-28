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
#include "mupdf/pdf.h"

struct pdf_graft_map
{
	int refs;
	int len;
	pdf_document *src;
	pdf_document *dst;
	int *dst_from_src;
	int *pending; /* Cove: numbers given out, their objects not copied yet */
	int num_pending;
};

pdf_graft_map *
pdf_new_graft_map(fz_context *ctx, pdf_document *dst)
{
	pdf_graft_map *map = NULL;

	if (dst == NULL)
		fz_throw(ctx, FZ_ERROR_ARGUMENT, "cannot create graft make without a destination document");

	map = fz_malloc_struct(ctx, pdf_graft_map);

	map->dst = pdf_keep_document(ctx, dst);
	map->refs = 1;
	return map;
}

pdf_graft_map *
pdf_keep_graft_map(fz_context *ctx, pdf_graft_map *map)
{
	return fz_keep_imp(ctx, map, &map->refs);
}

void
pdf_drop_graft_map(fz_context *ctx, pdf_graft_map *map)
{
	if (fz_drop_imp(ctx, map, &map->refs))
	{
		pdf_drop_document(ctx, map->src);
		pdf_drop_document(ctx, map->dst);
		fz_free(ctx, map->dst_from_src);
		fz_free(ctx, map->pending);
		fz_free(ctx, map);
	}
}

pdf_obj *
pdf_graft_object(fz_context *ctx, pdf_document *dst, pdf_obj *obj)
{
	pdf_document *src;
	pdf_graft_map *map;

	/* Primitive objects are not bound to a document, so can be re-used as is. */
	src = pdf_get_bound_document(ctx, obj);
	if (src == NULL)
		return pdf_keep_obj(ctx, obj);

	map = pdf_new_graft_map(ctx, dst);

	fz_try(ctx)
		obj = pdf_graft_mapped_object(ctx, map, obj);
	fz_always(ctx)
		pdf_drop_graft_map(ctx, map);
	fz_catch(ctx)
		fz_rethrow(ctx);

	return obj;
}

/* Cove: copies a value as far as the next reference. What that leads to waits
 * in map->pending. Followed at once, three hundred bookmarks in a row went as
 * many calls deep and ran out of room halfway. */
static pdf_obj *
graft_value(fz_context *ctx, pdf_graft_map *map, pdf_obj *obj)
{
	pdf_obj *copy = NULL;
	int num, len, i;

	fz_var(copy);

	/* Primitive objects are not bound to a document, so can be re-used as is. */
	if (!pdf_get_bound_document(ctx, obj))
		return pdf_keep_obj(ctx, obj);

	if (pdf_is_indirect(ctx, obj))
	{
		num = pdf_to_num(ctx, obj);
		/* Cove: a reference to an object the file does not have is null, as
		 * the PDF standard says. It used to fail the whole copy. */
		if (num < 1 || num >= pdf_xref_len(ctx, map->src))
			return PDF_NULL;
		if (num >= map->len)
			fz_throw(ctx, FZ_ERROR_ARGUMENT, "source object number out of range");
		if (map->dst_from_src[num] == 0)
		{
			map->dst_from_src[num] = pdf_create_object(ctx, map->dst);
			map->pending[map->num_pending++] = num;
		}
		return pdf_new_indirect(ctx, map->dst, map->dst_from_src[num], 0);
	}

	fz_try(ctx)
	{
		if (pdf_is_dict(ctx, obj))
		{
			len = pdf_dict_len(ctx, obj);
			copy = pdf_new_dict(ctx, map->dst, len);
			for (i = 0; i < len; i++)
				pdf_dict_put_drop(ctx, copy, pdf_dict_get_key(ctx, obj, i),
					graft_value(ctx, map, pdf_dict_get_val(ctx, obj, i)));
		}
		else
		{
			len = pdf_array_len(ctx, obj);
			copy = pdf_new_array(ctx, map->dst, len);
			for (i = 0; i < len; i++)
				pdf_array_push_drop(ctx, copy, graft_value(ctx, map, pdf_array_get(ctx, obj, i)));
		}
	}
	fz_catch(ctx)
	{
		pdf_drop_obj(ctx, copy);
		fz_rethrow(ctx);
	}
	return copy;
}

static void
graft_pending_object(fz_context *ctx, pdf_graft_map *map, int src_num)
{
	pdf_obj *obj = NULL;
	pdf_obj *copy = NULL;
	pdf_obj *ref = NULL;
	fz_buffer *buffer = NULL;
	int num = map->dst_from_src[src_num];

	fz_var(obj);
	fz_var(copy);
	fz_var(ref);
	fz_var(buffer);

	fz_try(ctx)
	{
		obj = pdf_new_indirect(ctx, map->src, src_num, 0);
		copy = graft_value(ctx, map, pdf_resolve_indirect(ctx, obj));
		pdf_update_object(ctx, map->dst, num, copy);
		if (pdf_is_stream(ctx, obj))
		{
			ref = pdf_new_indirect(ctx, map->dst, num, 0);
			buffer = pdf_load_raw_stream_number(ctx, map->src, src_num);
			pdf_update_stream(ctx, map->dst, ref, buffer, 1);
		}
	}
	fz_always(ctx)
	{
		fz_drop_buffer(ctx, buffer);
		pdf_drop_obj(ctx, ref);
		pdf_drop_obj(ctx, copy);
		pdf_drop_obj(ctx, obj);
	}
	fz_catch(ctx)
		fz_rethrow(ctx);
}

pdf_obj *
pdf_graft_mapped_object(fz_context *ctx, pdf_graft_map *map, pdf_obj *obj)
{
	pdf_obj *copy = NULL;
	pdf_document *src;

	/* Primitive objects are not bound to a document, so can be re-used as is. */
	src = pdf_get_bound_document(ctx, obj);
	if (!src)
		return pdf_keep_obj(ctx, obj);

	if (map->src && src != map->src)
		fz_throw(ctx, FZ_ERROR_ARGUMENT, "grafted objects must all belong to the same source document");

	if (map->src == NULL)
	{
		int len = pdf_xref_len(ctx, src);
		int *pending = fz_calloc(ctx, len, sizeof(int));
		fz_try(ctx)
			map->dst_from_src = fz_calloc(ctx, len, sizeof(int));
		fz_catch(ctx)
		{
			fz_free(ctx, pending);
			fz_rethrow(ctx);
		}
		map->pending = pending;
		map->len = len;
		map->src = pdf_keep_document(ctx, src);
	}

	fz_var(copy);
	fz_try(ctx)
	{
		copy = graft_value(ctx, map, obj);
		while (map->num_pending > 0)
			graft_pending_object(ctx, map, map->pending[--map->num_pending]);
	}
	fz_catch(ctx)
	{
		map->num_pending = 0;
		pdf_drop_obj(ctx, copy);
		fz_rethrow(ctx);
	}
	return copy;
}

void pdf_graft_mapped_page(fz_context *ctx, pdf_graft_map *map, int page_to, pdf_document *src, int page_from)
{
	pdf_obj *page_ref;
	pdf_obj *page_dict = NULL;
	pdf_obj *obj;
	pdf_obj *ref = NULL;
	int i;
	pdf_document *dst = map->dst;

	/* Copy as few key/value pairs as we can. Do not include items that reference other pages. */
	static pdf_obj * const copy_list[] = {
		PDF_NAME(Contents),
		PDF_NAME(Resources),
		PDF_NAME(MediaBox),
		PDF_NAME(CropBox),
		PDF_NAME(BleedBox),
		PDF_NAME(TrimBox),
		PDF_NAME(ArtBox),
		PDF_NAME(Rotate),
		PDF_NAME(UserUnit)
	};

	fz_var(ref);
	fz_var(page_dict);

	fz_try(ctx)
	{
		page_ref = pdf_lookup_page_obj(ctx, src, page_from);

		/* Make a new page object dictionary to hold the items we copy from the source page. */
		page_dict = pdf_new_dict(ctx, dst, 4);

		pdf_dict_put(ctx, page_dict, PDF_NAME(Type), PDF_NAME(Page));

		for (i = 0; i < (int)nelem(copy_list); i++)
		{
			obj = pdf_dict_get_inheritable(ctx, page_ref, copy_list[i]);
			if (obj != NULL)
				pdf_dict_put_drop(ctx, page_dict, copy_list[i], pdf_graft_mapped_object(ctx, map, obj));
		}

		/* Add the page object to the destination document. */
		ref = pdf_add_object(ctx, dst, page_dict);

		/* Insert it into the page tree. */
		pdf_insert_page(ctx, dst, page_to, ref);
	}
	fz_always(ctx)
	{
		pdf_drop_obj(ctx, page_dict);
		pdf_drop_obj(ctx, ref);
	}
	fz_catch(ctx)
	{
		fz_rethrow(ctx);
	}
}

void pdf_graft_page(fz_context *ctx, pdf_document *dst, int page_to, pdf_document *src, int page_from)
{
	pdf_graft_map *map = pdf_new_graft_map(ctx, dst);
	fz_try(ctx)
		pdf_graft_mapped_page(ctx, map, page_to, src, page_from);
	fz_always(ctx)
		pdf_drop_graft_map(ctx, map);
	fz_catch(ctx)
		fz_rethrow(ctx);
}
