#include "internal.h"

/* One of the fonts every PDF reader has, such as Helvetica-Bold. */
fz_font *mupdf_new_base14_font(fz_context *ctx, const char *name, mupdf_error_t **errptr)
{
    fz_font *font = NULL;
    fz_try(ctx)
    {
        int size;
        const unsigned char *data = fz_lookup_base14_font(ctx, name, &size);
        if (!data)
            fz_throw(ctx, FZ_ERROR_ARGUMENT, "no font named %s", name);
        font = fz_new_font_from_memory(ctx, name, data, size, 0, 0);
    }
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return font;
}

fz_font *mupdf_new_font_from_buffer(fz_context *ctx, const char *name, int index, fz_buffer *buffer, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_font*, NULL, fz_new_font_from_buffer(ctx, name, buffer, index, 0));
}

/* The font reads data for as long as it lives. */
fz_font *mupdf_new_font_from_memory(fz_context *ctx, const char *name, int index, const unsigned char *data, int len, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_font*, NULL, fz_new_font_from_memory(ctx, name, data, len, index, 0));
}

int mupdf_encode_character(fz_context *ctx, fz_font *font, int unicode, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, fz_encode_character(ctx, font, unicode));
}

float mupdf_advance_glyph(fz_context *ctx, fz_font *font, int glyph, mupdf_error_t **errptr)
{
    TRY_CATCH(float, 0.0, fz_advance_glyph(ctx, font, glyph, 0));
}

/* 0 when neither the font nor a fallback draws the character. */
int mupdf_has_drawing(fz_context *ctx, fz_font *font, int unicode, mupdf_error_t **errptr)
{
    fz_font *fallback;
    TRY_CATCH(int, 0, fz_encode_character_with_fallback(ctx, font, unicode, 0, FZ_LANG_UNSET, &fallback));
}
