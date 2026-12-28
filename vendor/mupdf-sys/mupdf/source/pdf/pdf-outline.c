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
#include "pdf-annot-imp.h"

/* Cove: reads along First and Next only. MuPDF first put wrong Parent, Prev
 * and Last links right in the document, which then counted as edited. */
static void
load_outline_entries(fz_context *ctx, pdf_document *doc, pdf_obj *dict, pdf_mark_bits *marks, fz_outline **tail, int depth)
{
	pdf_obj *obj;

	for (; pdf_is_dict(ctx, dict); dict = pdf_dict_get(ctx, dict, PDF_NAME(Next)))
	{
		fz_outline *node;

		if (pdf_mark_bits_set(ctx, marks, dict))
			fz_throw(ctx, FZ_ERROR_FORMAT, "Cycle detected in outlines");
		if (!pdf_is_indirect(ctx, dict))
			fz_throw(ctx, FZ_ERROR_FORMAT, "Non-indirect outline entry discovered");

		node = *tail = fz_new_outline(ctx);
		tail = &node->next;

		obj = pdf_dict_get(ctx, dict, PDF_NAME(Title));
		if (obj)
			node->title = fz_strdup(ctx, pdf_to_text_string(ctx, obj));
		obj = pdf_dict_get(ctx, dict, PDF_NAME(Dest));
		if (obj)
			node->uri = pdf_parse_link_dest(ctx, doc, obj);
		else if ((obj = pdf_dict_get(ctx, dict, PDF_NAME(A))) != NULL)
			node->uri = pdf_parse_link_action(ctx, doc, obj, -1);
		node->page = fz_resolve_link(ctx, &doc->super, node->uri, &node->x, &node->y);
		node->is_open = pdf_dict_get_int(ctx, dict, PDF_NAME(Count)) > 0;

		if (depth < FZ_MAX_OUTLINE_DEPTH)
			load_outline_entries(ctx, doc, pdf_dict_get(ctx, dict, PDF_NAME(First)), marks, &node->down, depth + 1);
	}
}

fz_outline *
pdf_load_outline(fz_context *ctx, pdf_document *doc)
{
	pdf_mark_bits *marks = pdf_new_mark_bits(ctx, doc);
	fz_outline *head = NULL;

	fz_var(head);
	fz_try(ctx)
		load_outline_entries(ctx, doc, pdf_dict_getp(ctx, pdf_trailer(ctx, doc), "Root/Outlines/First"), marks, &head, 0);
	fz_always(ctx)
		pdf_drop_mark_bits(ctx, marks);
	fz_catch(ctx)
	{
		fz_drop_outline(ctx, head);
		fz_rethrow(ctx);
	}

	return head;
}
