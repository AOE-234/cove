#include "internal.h"

/* Use the same tile decoder as a PDF image. An already-decoded pixmap
 * bypasses subarea decoding and power-of-two reduction when zoomed out,
 * so its preview can differ from the identical samples in a saved PDF. */
static fz_image *sample_plane(fz_context *ctx, fz_pixmap *pix, fz_image *mask)
{
    fz_compressed_buffer *buf;
    if (pix->stride != (ptrdiff_t)pix->w * pix->n || pix->h <= 0 || pix->w <= 0)
        fz_throw(ctx, FZ_ERROR_ARGUMENT, "invalid sample plane");
    buf = fz_new_compressed_buffer(ctx);
    fz_try(ctx)
    {
        buf->params.type = FZ_IMAGE_RAW;
        buf->buffer = fz_new_buffer_from_copied_data(ctx, pix->samples, (size_t)pix->stride * pix->h);
    }
    fz_catch(ctx)
    {
        fz_drop_compressed_buffer(ctx, buf);
        fz_rethrow(ctx);
    }
    /* The constructor consumes buf even on failure, and retains mask. */
    return fz_new_image_from_compressed_buffer(ctx, pix->w, pix->h, 8,
        pix->colorspace, 96, 96, 1, 0, NULL, NULL, buf, mask);
}

fz_image *mupdf_new_sampled_image(fz_context *ctx, fz_pixmap *colors, fz_pixmap *coverage, mupdf_error_t **errptr)
{
    fz_image *mask = NULL, *image = NULL;
    fz_var(mask);
    fz_var(image);
    fz_try(ctx)
    {
        if (coverage)
            mask = sample_plane(ctx, coverage, NULL);
        image = sample_plane(ctx, colors, mask);
    }
    fz_always(ctx)
        fz_drop_image(ctx, mask);
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return image;
}

/* Image */
fz_image *mupdf_new_image_from_pixmap(fz_context *ctx, fz_pixmap *pixmap, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_image*, NULL, fz_new_image_from_pixmap(ctx, pixmap, NULL));
}

fz_image *mupdf_new_image_from_file(fz_context *ctx, const char *filename, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_image*, NULL, fz_new_image_from_file(ctx, filename));
}

fz_image *mupdf_new_image_from_buffer(fz_context *ctx, fz_buffer *buffer, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_image*, NULL, fz_new_image_from_buffer(ctx, buffer));
}

fz_image *mupdf_new_image_from_display_list(fz_context *ctx, fz_display_list *list, float w, float h, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_image*, NULL, fz_new_image_from_display_list(ctx, w, h, list));
}

fz_pixmap *mupdf_get_pixmap_from_image(fz_context *ctx, fz_image *image, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_pixmap*, NULL, fz_get_pixmap_from_image(ctx, image, NULL, NULL, NULL, NULL));
}
