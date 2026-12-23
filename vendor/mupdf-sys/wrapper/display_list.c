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

/* On the display's own colors, see fz_set_screen_profile. */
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

/* mupdf/source/fitz/color-imp.h, which the wrapper cannot include. */
void fz_set_screen_profile(fz_context *ctx, const unsigned char *data, size_t size);

/* The main display's ICC profile, for run_for_display. Set it before any
 * page is drawn. */
void mupdf_set_screen_profile(fz_context *ctx, const unsigned char *data, size_t size, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(fz_set_screen_profile(ctx, data, size));
}
