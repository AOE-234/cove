#include "internal.h"

#define WIN32_LEAN_AND_MEAN
#include <windows.h>

/* MuPDF holds these for a few instructions at a time. */
static SRWLOCK locks[FZ_LOCK_MAX];

static void lock(void *user, int which)
{
    (void)user;
    AcquireSRWLockExclusive(&locks[which]);
}

static void unlock(void *user, int which)
{
    (void)user;
    ReleaseSRWLockExclusive(&locks[which]);
}

static const fz_locks_context lock_functions = { NULL, lock, unlock };

/* The context every thread clones, or NULL. It has no document handlers:
 * pdf_open_document_with_stream needs none, and nothing but a PDF can open. */
fz_context *mupdf_new_base_context(void)
{
    fz_context *ctx = fz_new_context(NULL, &lock_functions, FZ_STORE_DEFAULT);
    if (ctx)
    {
        /* Nobody reads what MuPDF would print. */
        fz_set_warning_callback(ctx, NULL, NULL);
        fz_set_error_callback(ctx, NULL, NULL);
    }
    return ctx;
}
