#include "internal.h"

fz_buffer *mupdf_new_buffer(fz_context *ctx, size_t capacity, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_buffer*, NULL, fz_new_whole_file_buffer(ctx, capacity));
}

void mupdf_buffer_write_bytes(fz_context *ctx, fz_buffer *buf, const unsigned char *bytes, size_t len, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(fz_append_data(ctx, buf, bytes, len));
}

/* The bytes stay the caller's, who never frees them. */
fz_buffer *mupdf_new_buffer_from_static(fz_context *ctx, const unsigned char *bytes, size_t len, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_buffer*, NULL, fz_new_buffer_from_shared_data(ctx, bytes, len));
}

/* From now on the bytes neither move nor change, whoever holds the buffer. */
void mupdf_fix_buffer(fz_buffer *buf)
{
    buf->fixed = 1;
}

/* Whether anybody but the caller holds the buffer. */
bool mupdf_buffer_is_held(fz_buffer *buf)
{
    return fz_count_refs(&buf->refs) > 1;
}
