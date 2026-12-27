#include "internal.h"

fz_display_list *mupdf_new_display_list(fz_context *ctx, fz_rect mediabox, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_display_list*, NULL, fz_new_display_list(ctx, mediabox));
}

fz_stext_page *mupdf_display_list_to_text_page(fz_context *ctx, fz_display_list *list, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_stext_page*, NULL, fz_new_stext_page_from_display_list(ctx, list, NULL));
}

void mupdf_display_list_run(fz_context *ctx, fz_display_list *list, fz_device *device, fz_matrix ctm, fz_rect area, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(fz_run_display_list(ctx, list, device, ctm, area, NULL));
}

/* In the display's own colors, see mupdf/source/fitz/colorspace.c. */
void mupdf_display_list_run_for_display(fz_context *ctx, fz_display_list *list, fz_device *device, fz_matrix ctm, fz_rect area, mupdf_error_t **errptr)
{
    int previous = ctx->cove_display;
    ctx->cove_display = 1;
    fz_try(ctx)
        fz_run_display_list(ctx, list, device, ctm, area, NULL);
    fz_always(ctx)
        ctx->cove_display = previous;
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
}

/* Some rows of the page, from row y down, as packed RGB on white paper. Other
 * threads draw the other rows, and all share the pictures they decode. */
void mupdf_display_list_draw_rows(fz_context *ctx, fz_display_list *list, fz_matrix ctm, int x, int y, int width, int rows, unsigned char *rgb, mupdf_error_t **errptr)
{
    fz_pixmap *pixmap = NULL;
    fz_device *device = NULL;
    fz_rect area;
    int previous = ctx->cove_share_images;
    fz_var(pixmap);
    fz_var(device);
    ctx->cove_share_images = 1;
    fz_try(ctx)
    {
        memset(rgb, 255, (size_t)width * 3 * rows);
        pixmap = fz_new_pixmap_with_data(ctx, fz_device_rgb(ctx), width, rows, NULL, 0, width * 3, rgb);
        pixmap->x = x;
        pixmap->y = y;
        device = fz_new_draw_device(ctx, fz_identity, pixmap);
        /* A thin line or a picture fitted to whole pixels can reach past its box. */
        area = fz_expand_rect(fz_rect_from_irect(fz_pixmap_bbox(ctx, pixmap)), 2);
        fz_run_display_list(ctx, list, device, ctm, area, NULL);
        fz_close_device(ctx, device);
    }
    fz_always(ctx)
    {
        fz_drop_device(ctx, device);
        fz_drop_pixmap(ctx, pixmap);
        ctx->cove_share_images = previous;
    }
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
}
