// Copyright (C) 2025 Artifex Software, Inc.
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

// Internal PDF functions

#ifndef MUPDF_PDF_PDF_IMP_H

#define MUPDF_PDF_PDF_IMP_H

#include "mupdf/pdf.h"

void pdf_repair_xref_aux(fz_context *ctx, pdf_document *doc, void (*mid)(fz_context *ctx, pdf_document *doc));

pdf_obj *pdf_lookup_mcid_in_mcids(fz_context *ctx, int id, pdf_obj *mcids);

fz_irect pdf_redacted_pixels(fz_quad q, fz_matrix ctm, int w, int h);

void pdf_set_filter_caller(fz_context *ctx, pdf_processor *proc, pdf_cycle_list *cycle_up, pdf_processor *caller);
/* Marks an object on a walk, and says whether it was marked before. The first
 * call makes the marks. */
int pdf_walked_before(fz_context *ctx, pdf_document *doc, pdf_mark_bits **marks, pdf_obj *obj);

/* pdf_dict_get_inheritable for a page. */
pdf_obj *pdf_cove_page_get_inheritable(fz_context *ctx, pdf_page *page, pdf_obj *key);

/* Adds the entries of a new dictionary as they are read. After the last one,
 * pdf_cove_dict_added makes it what pdf_dict_put would have. */
void pdf_cove_dict_add(fz_context *ctx, pdf_obj *dict, pdf_obj *key, pdf_obj *val);
void pdf_cove_dict_added(fz_context *ctx, pdf_obj *dict);

int pdf_xref_has_room(pdf_document *doc, int64_t limit);
int pdf_match_tag_text(const char *text, size_t len, int uni);

void pdf_process_image_instances(fz_context *ctx, pdf_processor *proc, pdf_obj *contents, pdf_obj *res, fz_buffer **out_buf, pdf_obj **out_res);

/* Cove: layers, forms and patterns can name each other any number of times, so
 * a small file can ask for endless work. All that a page shows, down to its
 * letters and patterns, shares these. What is left when the steps run out shows,
 * layers begin and end without a name after too many of them, and forms and
 * patterns after the last one that counts are left out. */
#define MAX_LAYER_STEPS 10000000
#define MAX_LAYER_NAMES 1000000
#define MAX_FORMS 2000000

int pdf_resources_blend(fz_context *ctx, pdf_obj *rdb, pdf_cycle_list *cycle_up);

#endif /* MUPDF_PDF_PDF_IMP_H */
