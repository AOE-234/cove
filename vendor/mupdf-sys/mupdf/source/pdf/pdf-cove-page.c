/* Cove: finding a page in a page tree that is very deep, on many threads. */

#include "mupdf/fitz.h"
#include "mupdf/pdf.h"

#include "pdf-cove.h"

const fz_cove_readers *fz_cove_large_files;

/* Only a document as it is in its file. */
static int
is_unchanged(pdf_document *doc)
{
	return !doc->crypt && !doc->local_xref && !doc->num_incremental_sections && !doc->xref_base && !doc->repair_attempted;
}

pdf_obj *
pdf_cove_find_page(fz_context *ctx, pdf_document *doc, pdf_obj *node, int skip)
{
	fz_cove_table tables[16];
	int i, n = 0, start = pdf_to_num(ctx, node);
	pdf_xref_subsec *sub;
	const unsigned char *data;
	size_t size;
	fz_cove_found_page found = { 0 };
	pdf_obj *parent, *hit = NULL;

	if (!fz_cove_large_files || start <= 0 || skip < 0 || !is_unchanged(doc) || doc->bias)
		return NULL;
	data = fz_cove_static_data(ctx, doc->file, &size);
	for (i = 0; i < doc->num_xref_sections; i++)
	{
		for (sub = doc->xref_sections[i].subsec; sub; sub = sub->next)
		{
			if (n == (int)nelem(tables))
				return NULL;
			tables[n].entries = sub->table;
			tables[n].start = sub->start;
			tables[n++].count = sub->len;
		}
	}
	if (!data || !fz_cove_large_files->find_page(data, size, tables, n, pdf_xref_len(ctx, doc), start, skip, &found))
		return NULL;

	parent = pdf_load_object(ctx, doc, found.parent);
	hit = pdf_array_get(ctx, pdf_dict_get(ctx, parent, PDF_NAME(Kids)), found.index);
	/* The document holds it too. */
	pdf_drop_obj(ctx, parent);
	if (pdf_to_num(ctx, hit) != (int)found.page || !pdf_is_dict(ctx, hit))
		return NULL;
	doc->cove_page = found;
	doc->cove_page_start = start;
	return hit;
}

pdf_obj *
pdf_cove_page_inherits(fz_context *ctx, pdf_obj *page, pdf_obj * const *keys, pdf_obj **values, int n)
{
	static pdf_obj * const known[] = { PDF_NAME(MediaBox), PDF_NAME(CropBox), PDF_NAME(Rotate), PDF_NAME(Resources) };
	pdf_document *doc = pdf_get_bound_document(ctx, page);
	int i, k, num = pdf_to_num(ctx, page);
	pdf_obj *node;

	if (!doc || num <= 0 || num != (int)doc->cove_page.page || !is_unchanged(doc))
		return NULL;
	for (i = 0; i < n; i++)
	{
		for (k = 0; k < (int)nelem(known) && known[k] != keys[i]; k++);
		if (k == nelem(known))
			return NULL;
		if (!values[i] && doc->cove_page.holders[k])
		{
			node = pdf_load_object(ctx, doc, doc->cove_page.holders[k]);
			values[i] = pdf_dict_get(ctx, node, keys[i]);
			pdf_drop_obj(ctx, node);
		}
	}
	/* What is above the start is still to be looked at. */
	node = pdf_load_object(ctx, doc, doc->cove_page_start);
	pdf_drop_obj(ctx, node);
	return node;
}

/* From so many entries on, the threads are worth it. */
#define LARGE_TABLE 100000

int
pdf_cove_read_table(fz_context *ctx, pdf_document *doc, pdf_obj *dict, int64_t stm_ofs, const int *widths, int count, pdf_xref_entry *table)
{
	pdf_obj *filter = pdf_dict_get(ctx, dict, PDF_NAME(Filter));
	int flate = pdf_name_eq(ctx, filter, PDF_NAME(FlateDecode));
	int64_t length = pdf_dict_get_int64(ctx, dict, PDF_NAME(Length));
	const unsigned char *data;
	size_t len;

	if (!fz_cove_large_files || count < LARGE_TABLE || (filter && !flate) || pdf_dict_get(ctx, dict, PDF_NAME(DecodeParms)) ||
		pdf_is_indirect(ctx, pdf_dict_get(ctx, dict, PDF_NAME(Length))))
		return 0;
	data = fz_cove_static_data(ctx, doc->file, &len);
	if (!data || length <= 0 || stm_ofs <= 0 || (uint64_t)stm_ofs > len || (uint64_t)length > len - stm_ofs)
		return 0;
	return fz_cove_large_files->read_table(data + stm_ofs, length, flate, widths, count, table);
}

int
pdf_cove_check_table(fz_context *ctx, pdf_document *doc)
{
	const pdf_xref_subsec *sub = doc->num_xref_sections == 1 && !doc->local_xref ? doc->xref_sections[0].subsec : NULL;
	return fz_cove_large_files && sub && !sub->next && sub->start == 0 && sub->len >= LARGE_TABLE &&
		fz_cove_large_files->check_table(sub->table, sub->len, doc->file_size);
}
