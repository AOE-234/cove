#include "internal.h"
#include "metal/cove_metal.h"

#include <os/lock.h>
#include <sys/sysctl.h>

/* The Mac's pthread mutex hands itself over through the kernel when threads
 * meet. MuPDF holds these for a few instructions at a time, which is what
 * the unfair lock is for. Each has a cache line of its own, so that threads
 * at one do not hold up those at another. See vendor/PATCHES.md. */
static struct { _Alignas(128) os_unfair_lock lock; } locks[FZ_LOCK_MAX];

static void lock(void *user, int which)
{
    (void)user;
    os_unfair_lock_lock(&locks[which].lock);
}

static void unlock(void *user, int which)
{
    (void)user;
    os_unfair_lock_unlock(&locks[which].lock);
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

/* The cores for heavy work: all but those macOS calls efficiency cores. */
int mupdf_fast_cores(void)
{
    int levels = 0, cores = 0, level;
    size_t len = sizeof levels;

    if (sysctlbyname("hw.nperflevels", &levels, &len, NULL, 0) != 0)
        return 1;
    for (level = 0; level < levels; level++)
    {
        char key[64], name[32] = "";
        int count = 0;

        snprintf(key, sizeof key, "hw.perflevel%d.name", level);
        len = sizeof name - 1;
        (void)sysctlbyname(key, name, &len, NULL, 0);
        snprintf(key, sizeof key, "hw.perflevel%d.physicalcpu", level);
        len = sizeof count;
        if (strcmp(name, "Efficiency") != 0 && sysctlbyname(key, &count, &len, NULL, 0) == 0)
            cores += count;
    }
    return cores > 0 ? cores : 1;
}

void mupdf_prepare_gpu(void)
{
    cove_metal_init();
}
