#include "internal.h"

pdf_annot *mupdf_pdf_create_annot(fz_context *ctx, pdf_page *page, int subtype, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_annot*, NULL, pdf_create_annot(ctx, page, subtype));
}

void mupdf_pdf_delete_annot(fz_context *ctx, pdf_page *page, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_delete_annot(ctx, page, annot));
}

bool mupdf_pdf_update_page(fz_context *ctx, pdf_page *page, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_update_page(ctx, page));
}

bool mupdf_pdf_redact_page_with_options(fz_context *ctx, pdf_page *page, pdf_redact_options *opts, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_redact_page(ctx, page->doc, page, opts));
}

void mupdf_pdf_check_page_is_read(fz_context *ctx, pdf_page *page, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_check_page_is_read(ctx, page));
}

void mupdf_pdf_filter_page_contents(fz_context *ctx, pdf_page *page, pdf_filter_options *filter, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_filter_page_contents(ctx, page->doc, page, filter));
}

void mupdf_pdf_page_set_rotation(fz_context *ctx, pdf_page *page, int rotation, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(
        if (rotation % 90)
            fz_throw(ctx, FZ_ERROR_ARGUMENT, "rotation not multiple of 90");
        pdf_dict_put_int(ctx, page->obj, PDF_NAME(Rotate), rotation)
    );
}

fz_matrix mupdf_pdf_page_transform(fz_context *ctx, pdf_page *page, mupdf_error_t **errptr)
{
    fz_matrix ctm = fz_identity;
    fz_try(ctx)
        pdf_page_transform(ctx, page, NULL, &ctm);
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return ctm;
}
