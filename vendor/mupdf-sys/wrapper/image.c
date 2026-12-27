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

/* Rows of 1 or 3 components with a PNG filter byte in front of each, deflated
 * once. The screen reads the same stream that a saved PDF receives. */
unsigned char *mupdf_deflate(fz_context *ctx, const unsigned char *data, size_t len, size_t *out, mupdf_error_t **errptr)
{
    TRY_CATCH(unsigned char*, NULL, fz_new_deflated_data(ctx, out, data, len, FZ_DEFLATE_BEST_SPEED));
}

fz_image *mupdf_new_packed_image(fz_context *ctx, int w, int h, int n, const unsigned char *data, size_t len, fz_image *mask, mupdf_error_t **errptr)
{
    fz_compressed_buffer *buf = NULL;
    fz_var(buf);
    fz_try(ctx)
    {
        if (w <= 0 || h <= 0 || (n != 1 && n != 3))
            fz_throw(ctx, FZ_ERROR_ARGUMENT, "invalid packed image");
        buf = fz_new_compressed_buffer(ctx);
        buf->params.type = FZ_IMAGE_FLATE;
        buf->params.u.flate.columns = w;
        buf->params.u.flate.colors = n;
        buf->params.u.flate.bpc = 8;
        buf->params.u.flate.predictor = 15;
        buf->buffer = fz_new_buffer_from_copied_data(ctx, data, len);
    }
    fz_catch(ctx)
    {
        fz_drop_compressed_buffer(ctx, buf);
        mupdf_save_error(ctx, errptr);
        return NULL;
    }
    /* The constructor consumes buf even on failure, and retains mask. */
    TRY_CATCH(fz_image*, NULL, fz_new_image_from_compressed_buffer(ctx, w, h, 8,
        n == 1 ? fz_device_gray(ctx) : fz_device_rgb(ctx), 96, 96, 1, 0, NULL, NULL, buf, mask));
}

/* The same picture and mask in fewer bytes. Too slow for the screen, but a
 * saved copy stays that size for good. */
fz_image *mupdf_repack_image(fz_context *ctx, fz_image *image, mupdf_error_t **errptr)
{
    fz_compressed_buffer *buf = NULL;
    fz_stream *packed = NULL, *rows = NULL;
    fz_buffer *plain = NULL;
    unsigned char *data = NULL;
    fz_image *mask = NULL, *out = NULL;
    size_t len = 0;
    fz_var(packed);
    fz_var(rows);
    fz_var(plain);
    fz_var(data);
    fz_var(mask);
    fz_var(out);
    fz_try(ctx)
    {
        buf = fz_compressed_image_buffer(ctx, image);
        if (!buf || buf->params.type != FZ_IMAGE_FLATE || buf->params.u.flate.predictor != 15)
            out = fz_keep_image(ctx, image);
        else
        {
            packed = fz_open_buffer(ctx, buf->buffer);
            rows = fz_open_flated(ctx, packed, 15);
            plain = fz_read_all(ctx, rows, (size_t)(image->w * (size_t)image->n + 1) * image->h);
            data = fz_new_deflated_data_from_buffer(ctx, &len, plain, FZ_DEFLATE_DEFAULT);
            if (image->mask)
            {
                mask = mupdf_repack_image(ctx, image->mask, errptr);
                if (!mask)
                    break;
            }
            out = mupdf_new_packed_image(ctx, image->w, image->h, image->n, data, len, mask, errptr);
        }
    }
    fz_always(ctx)
    {
        fz_drop_image(ctx, mask);
        fz_free(ctx, data);
        fz_drop_buffer(ctx, plain);
        fz_drop_stream(ctx, rows);
        fz_drop_stream(ctx, packed);
    }
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return out;
}

/* One bit per sample: 0 paints, as in a PDF stencil. */
fz_image *mupdf_new_stencil(fz_context *ctx, int w, int h, const unsigned char *bits, size_t len, mupdf_error_t **errptr)
{
    fz_compressed_buffer *buf = NULL;
    fz_image *image = NULL;
    fz_var(buf);
    fz_try(ctx)
    {
        if (w <= 0 || h <= 0 || len != ((size_t)w + 7) / 8 * h)
            fz_throw(ctx, FZ_ERROR_ARGUMENT, "invalid stencil");
        buf = fz_new_compressed_buffer(ctx);
        buf->params.type = FZ_IMAGE_RAW;
        buf->buffer = fz_new_buffer_from_copied_data(ctx, bits, len);
    }
    fz_catch(ctx)
    {
        fz_drop_compressed_buffer(ctx, buf);
        mupdf_save_error(ctx, errptr);
        return NULL;
    }
    /* The constructor consumes buf even on failure. */
    TRY_CATCH(fz_image*, NULL, fz_new_image_from_compressed_buffer(ctx, w, h, 1,
        NULL, 96, 96, 1, 1, NULL, NULL, buf, NULL));
}

fz_image *mupdf_new_image_from_pixmap(fz_context *ctx, fz_pixmap *pixmap, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_image*, NULL, fz_new_image_from_pixmap(ctx, pixmap, NULL));
}

fz_image *mupdf_new_image_from_buffer(fz_context *ctx, fz_buffer *buffer, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_image*, NULL, fz_new_image_from_buffer(ctx, buffer));
}

fz_pixmap *mupdf_get_pixmap_from_image(fz_context *ctx, fz_image *image, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_pixmap*, NULL, fz_get_pixmap_from_image(ctx, image, NULL, NULL, NULL, NULL));
}
