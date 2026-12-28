#include "internal.h"

/* Where redaction looks for a letter of span, before the letter gets its size
 * and place: the same box as in filter_show_char (pdf-op-filter.c). */
fz_rect mupdf_letter_box(fz_context *ctx, const fz_text_span *span, int glyph, mupdf_error_t **errptr)
{
    fz_rect box = fz_empty_rect;
    fz_try(ctx)
    {
        fz_font *font = span->font;
        float advance = fz_advance_glyph(ctx, font, glyph, span->wmode);
        if (span->wmode == 0)
            box = fz_make_rect(0, fz_font_descender(ctx, font), advance, fz_font_ascender(ctx, font));
        else
        {
            fz_rect widest = fz_font_bbox(ctx, font);
            box = fz_make_rect(widest.x0, 0, widest.x1, advance);
        }
    }
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return box;
}
