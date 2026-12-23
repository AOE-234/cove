#include "internal.h"

void mupdf_save_error(fz_context *ctx, mupdf_error_t **errptr)
{
    int type = fz_caught(ctx);
    const char *message = fz_caught_message(ctx);
    mupdf_error_t *err = malloc(sizeof(mupdf_error_t));
    err->type = type;
    err->message = strdup(message);
    *errptr = err;
}

void mupdf_drop_error(mupdf_error_t *err)
{
    free(err->message);
    free(err);
}
