#ifndef WRAPPER_INTERNAL_H
#define WRAPPER_INTERNAL_H

#include <stdbool.h>
#include <stdlib.h>
#include <string.h>
#include <assert.h>

#include "mupdf/fitz.h"
#include "mupdf/pdf.h"

typedef struct mupdf_error
{
    int type;
    char *message;
} mupdf_error_t;

void mupdf_save_error(fz_context *ctx, mupdf_error_t **errptr);

/* Every call that can throw goes through one of these. MuPDF ends the whole
 * program when it throws and nothing catches. */
#define TRY_CATCH(ty, init, call) \
do { \
    ty result = init; \
    fz_try(ctx) \
    { \
        result = call; \
    } \
    fz_catch(ctx) \
    { \
        mupdf_save_error(ctx, errptr); \
    } \
    return result; \
} while (0)

#define TRY_CATCH_VOID(call) \
do { \
    fz_try(ctx) \
    { \
        call; \
    } \
    fz_catch(ctx) \
    { \
        mupdf_save_error(ctx, errptr); \
    } \
} while (0)

/* For a call that only lends its object. */
#define TRY_CATCH_KEEP(call) TRY_CATCH(pdf_obj*, NULL, pdf_keep_obj(ctx, call))

#endif /* WRAPPER_INTERNAL_H */
