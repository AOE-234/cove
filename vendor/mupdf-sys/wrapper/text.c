#include "internal.h"

/* Where redaction looks for a letter of span, before the letter gets its size
 * and place. */
fz_rect mupdf_letter_box(fz_context *ctx, const fz_text_span *span, int glyph, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_rect, fz_empty_rect, pdf_letter_box(ctx, span->font, glyph, span->wmode));
}
