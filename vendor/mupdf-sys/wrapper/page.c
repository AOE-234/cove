#include "internal.h"
#include <dispatch/dispatch.h>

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

/* If the kernel for long contents gives up in the middle, its marks stay in the
 * list, so the page starts over, and MuPDF reads all contents. */
static fz_display_list *record_for_target(fz_context *ctx, fz_page *page)
{
    fz_cove_target *target = ctx->cove_target;
    const fz_cove_target before = *target;
    fz_display_list *list = fz_new_display_list_from_page(ctx, page);
    if (target->contents == FZ_COVE_GAVE_UP)
    {
        fz_drop_display_list(ctx, list);
        fz_drop_shade(ctx, target->mesh);
        fz_drop_pixmap(ctx, target->mesh_pixels);
        *target = before;
        target->contents = FZ_COVE_MUPDF;
        list = fz_new_display_list_from_page(ctx, page);
    }
    return pdf_cove_draw_loose_marks(ctx, list);
}

/* For drawing the page once, at one size: `ctm` maps the list to pixels, of
 * which `box` holds the page. See mupdf/fitz/cove.h. */
fz_display_list *mupdf_page_to_display_list_for(fz_context *ctx, fz_page *page, const fz_cove_kernels *kernels, fz_matrix ctm, fz_irect box, mupdf_error_t **errptr)
{
    fz_cove_target target = { kernels, { ctm.a, ctm.b, ctm.c, ctm.d, ctm.e, ctm.f }, box };
    fz_display_list *list = NULL;
    dispatch_group_t colors = dispatch_group_create();
    target.color_jobs = colors;
    fz_var(target);
    fz_try(ctx)
    {
        fz_rect page_box = fz_bound_page(ctx, page);
        const double scales[2] = {
            (box.x1 - box.x0) / ((double)page_box.x1 - page_box.x0),
            (box.y1 - box.y0) / ((double)page_box.y1 - page_box.y0) };
        // The page fills its pixels one way: the scale was rounded from this.
        for (int i = 0; i < 2 && ctm.b == 0 && ctm.c == 0 && ctm.a == ctm.d; i++)
            if ((float)scales[i] == ctm.a)
                target.ctm[0] = target.ctm[3] = scales[i];
        ctx->cove_target = &target;
        ctx->cove_only_drawing = 1;
        list = record_for_target(ctx, page);
    }
    fz_always(ctx)
    {
        dispatch_group_wait(colors, DISPATCH_TIME_FOREVER);
        dispatch_release(colors);
        ctx->cove_target = NULL;
        ctx->cove_only_drawing = 0;
        fz_drop_shade(ctx, target.mesh);
        fz_drop_pixmap(ctx, target.mesh_pixels);
    }
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return list;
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
