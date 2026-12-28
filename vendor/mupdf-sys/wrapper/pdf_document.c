#include "internal.h"
#include <limits.h>

pdf_document *mupdf_pdf_create_document(fz_context *ctx, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_document*, NULL, pdf_create_document(ctx));
}

pdf_document *mupdf_pdf_open_document_from_bytes(fz_context *ctx, fz_buffer *bytes, mupdf_error_t **errptr)
{
    pdf_document *pdf = NULL;
    fz_stream *stream = NULL;
    fz_var(stream);
    fz_try(ctx)
    {
        stream = fz_open_buffer(ctx, bytes);
        pdf = pdf_open_document_with_stream(ctx, stream);
    }
    fz_always(ctx)
        fz_drop_stream(ctx, stream);
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return pdf;
}

fz_buffer *mupdf_pdf_write_document(fz_context *ctx, pdf_document *pdf, pdf_write_options pwo, mupdf_error_t **errptr)
{
    fz_output *out = NULL;
    fz_buffer *buf = NULL;
    fz_var(out);
    fz_var(buf);
    fz_try(ctx)
    {
        buf = fz_new_whole_file_buffer(ctx, 8192);
        out = fz_new_output_with_buffer(ctx, buf);
        pdf_write_document(ctx, pdf, out, &pwo);
        fz_close_output(ctx, out);
    }
    fz_always(ctx)
        fz_drop_output(ctx, out);
    fz_catch(ctx)
    {
        fz_drop_buffer(ctx, buf);
        buf = NULL;
        mupdf_save_error(ctx, errptr);
    }
    return buf;
}

bool mupdf_needs_password(fz_context *ctx, fz_document *doc, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, fz_needs_password(ctx, doc));
}

bool mupdf_authenticate_password(fz_context *ctx, fz_document *doc, const char *password, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, fz_authenticate_password(ctx, doc, password));
}

int mupdf_document_page_count(fz_context *ctx, fz_document *doc, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, fz_count_pages(ctx, doc));
}

/* NULL when the document does not say. fz_free frees the text. */
char *mupdf_lookup_metadata(fz_context *ctx, fz_document *doc, const char *key, mupdf_error_t **errptr)
{
    char *value = NULL;
    fz_var(value);
    fz_try(ctx)
    {
        int len = fz_lookup_metadata(ctx, doc, key, NULL, 0);
        if (len == INT_MAX)
            fz_throw(ctx, FZ_ERROR_LIMIT, "metadata too long");
        if (len > 0)
        {
            ++len;
            value = fz_calloc(ctx, len, 1);
            fz_lookup_metadata(ctx, doc, key, value, len);
        }
    }
    fz_catch(ctx)
    {
        fz_free(ctx, value);
        value = NULL;
        mupdf_save_error(ctx, errptr);
    }
    return value;
}

fz_outline *mupdf_load_outline(fz_context *ctx, fz_document *doc, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_outline*, NULL, fz_load_outline(ctx, doc));
}

fz_link_dest mupdf_resolve_link_dest(fz_context *ctx, fz_document *doc, const char *uri, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_link_dest, {}, fz_resolve_link_dest(ctx, doc, uri));
}

pdf_obj *mupdf_pdf_add_object(fz_context *ctx, pdf_document *pdf, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_add_object(ctx, pdf, obj));
}

pdf_obj *mupdf_pdf_add_stream(fz_context *ctx, pdf_document *pdf, fz_buffer *buf, pdf_obj *obj, int compressed, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_add_stream(ctx, pdf, buf, obj, compressed));
}

pdf_obj *mupdf_pdf_create_object(fz_context *ctx, pdf_document *pdf, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_new_indirect(ctx, pdf, pdf_create_object(ctx, pdf), 0));
}

pdf_obj *mupdf_pdf_add_image(fz_context *ctx, pdf_document *pdf, fz_image *image, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_add_image(ctx, pdf, image));
}

void mupdf_pdf_bake_document(fz_context *ctx, pdf_document *pdf, bool bake_annots, bool bake_widgets, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_bake_document(ctx, pdf, bake_annots, bake_widgets));
}

pdf_obj *mupdf_pdf_trailer(fz_context *ctx, pdf_document *pdf, mupdf_error_t **errptr)
{
    TRY_CATCH_KEEP(pdf_trailer(ctx, pdf));
}

pdf_obj *mupdf_pdf_catalog(fz_context *ctx, pdf_document *pdf, mupdf_error_t **errptr)
{
    TRY_CATCH_KEEP(pdf_dict_get(ctx, pdf_trailer(ctx, pdf), PDF_NAME(Root)));
}

/* After a change to the settings for which layers show. */
void mupdf_pdf_reload_layers(fz_context *ctx, pdf_document *pdf)
{
    pdf_drop_ocg(ctx, pdf);
    pdf->ocg = NULL;
}

int mupdf_pdf_count_objects(fz_context *ctx, pdf_document *pdf, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_xref_len(ctx, pdf));
}

pdf_graft_map *mupdf_pdf_new_graft_map(fz_context *ctx, pdf_document *pdf, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_graft_map*, NULL, pdf_new_graft_map(ctx, pdf));
}

pdf_obj *mupdf_pdf_graft_mapped_object(fz_context *ctx, pdf_graft_map *map, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_graft_mapped_object(ctx, map, obj));
}

pdf_obj *mupdf_pdf_lookup_page_obj(fz_context *ctx, pdf_document *pdf, int page_no, mupdf_error_t **errptr)
{
    TRY_CATCH_KEEP(pdf_lookup_page_obj(ctx, pdf, page_no));
}

int mupdf_pdf_lookup_page_number(fz_context *ctx, pdf_document *pdf, pdf_obj *page_obj, mupdf_error_t **errptr)
{
    TRY_CATCH(int, -1, pdf_lookup_page_number(ctx, pdf, page_obj));
}

/* Before page page_no, or as the last one when that is -1. */
void mupdf_pdf_new_page(fz_context *ctx, pdf_document *pdf, int page_no, float width, float height, mupdf_error_t **errptr)
{
    pdf_obj *page = NULL;
    fz_var(page);
    fz_try(ctx)
    {
        page = pdf_add_page(ctx, pdf, fz_make_rect(0, 0, width, height), 0, NULL, NULL);
        pdf_insert_page(ctx, pdf, page_no, page);
    }
    fz_always(ctx)
        pdf_drop_obj(ctx, page);
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
}

void mupdf_pdf_insert_page(fz_context *ctx, pdf_document *pdf, int page_no, pdf_obj *page, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_insert_page(ctx, pdf, page_no, page));
}

void mupdf_pdf_delete_page(fz_context *ctx, pdf_document *pdf, int page_no, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_delete_page(ctx, pdf, page_no));
}

void mupdf_pdf_page_label(fz_context *ctx, pdf_document *pdf, int page_no, char *buf, size_t size, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_page_label(ctx, pdf, page_no, buf, size));
}
