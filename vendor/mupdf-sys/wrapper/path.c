#include "internal.h"

fz_path *mupdf_new_path(fz_context *ctx, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_path*, NULL, fz_new_path(ctx));
}

void mupdf_rectto(fz_context *ctx, fz_path *path, float x1, float y1, float x2, float y2, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(fz_rectto(ctx, path, x1, y1, x2, y2));
}

fz_rect mupdf_bound_path(fz_context *ctx, const fz_path *path, const fz_stroke_state *stroke, fz_matrix ctm, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_rect, {}, fz_bound_path(ctx, path, stroke, ctm));
}

void mupdf_walk_path(fz_context *ctx, const fz_path *path, const fz_path_walker *walker, void *arg, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(fz_walk_path(ctx, path, walker, arg));
}
