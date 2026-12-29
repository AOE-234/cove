#include "internal.h"

fz_page *mupdf_load_page(fz_context *ctx, fz_document *doc, int page_no, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_page*, NULL, fz_load_page(ctx, doc, page_no));
}

fz_rect mupdf_bound_page(fz_context *ctx, fz_page *page, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_rect, {}, fz_bound_page(ctx, page));
}

fz_pixmap *mupdf_page_to_pixmap(fz_context *ctx, fz_page *page, fz_matrix ctm, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_pixmap*, NULL, fz_new_pixmap_from_page(ctx, page, ctm, fz_device_rgb(ctx), 0));
}

fz_stext_page *mupdf_page_to_text_page(fz_context *ctx, fz_page *page, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_stext_page*, NULL, fz_new_stext_page_from_page(ctx, page, NULL));
}

fz_display_list *mupdf_page_to_display_list(fz_context *ctx, fz_page *page, bool annots, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_display_list*, NULL, annots
        ? fz_new_display_list_from_page(ctx, page)
        : fz_new_display_list_from_page_contents(ctx, page));
}

void mupdf_run_page_contents(fz_context *ctx, fz_page *page, fz_device *device, fz_matrix ctm, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(fz_run_page_contents(ctx, page, device, ctm, NULL));
}

/* Also text that shows nothing, and what is on a layer that is switched off. */
void mupdf_show_page_contents(fz_context *ctx, fz_page *page, fz_device *device, mupdf_error_t **errptr)
{
    pdf_page *pdf = pdf_page_from_fz_page(ctx, page);
    fz_try(ctx)
    {
        fz_enable_device_hints(ctx, device, FZ_COVE_ALL_TEXT);
        if (pdf)
            pdf_run_page_contents_with_usage(ctx, pdf, device, fz_identity, NULL, NULL);
        else
            fz_run_page_contents(ctx, page, device, fz_identity, NULL);
    }
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
}

void mupdf_run_page_annots(fz_context *ctx, fz_page *page, fz_device *device, fz_matrix ctm, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(fz_run_page_annots(ctx, page, device, ctm, NULL));
}

void mupdf_run_page_widgets(fz_context *ctx, fz_page *page, fz_device *device, fz_matrix ctm, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(fz_run_page_widgets(ctx, page, device, ctm, NULL));
}

fz_link *mupdf_load_links(fz_context *ctx, fz_page *page, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_link*, NULL, fz_load_links(ctx, page));
}
