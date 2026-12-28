#include "internal.h"

int mupdf_pdf_annot_type(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_annot_type(ctx, annot));
}

int mupdf_pdf_update_annot(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_update_annot(ctx, annot));
}

int mupdf_pdf_update_widget(fz_context *ctx, pdf_annot *widget, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_update_widget(ctx, widget));
}

void mupdf_pdf_dirty_widget(fz_context *ctx, pdf_annot *widget, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_dirty_obj(ctx, pdf_annot_obj(ctx, widget)));
}

enum pdf_widget_type mupdf_pdf_widget_type(fz_context *ctx, pdf_annot *widget, mupdf_error_t **errptr)
{
    TRY_CATCH(enum pdf_widget_type, PDF_WIDGET_TYPE_UNKNOWN, pdf_widget_type(ctx, widget));
}

char *mupdf_pdf_load_widget_field_name(fz_context *ctx, pdf_annot *widget, mupdf_error_t **errptr)
{
    TRY_CATCH(char*, NULL, pdf_load_field_name(ctx, pdf_annot_obj(ctx, widget)));
}

int mupdf_pdf_widget_field_flags(fz_context *ctx, pdf_annot *widget, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_field_flags(ctx, pdf_annot_obj(ctx, widget)));
}

char *mupdf_pdf_load_widget_field_value(fz_context *ctx, pdf_annot *widget, mupdf_error_t **errptr)
{
    TRY_CATCH(char*, NULL, pdf_load_field_value(ctx, pdf_annot_obj(ctx, widget)));
}

/* The document's own scripts for the field do not run. */
int mupdf_pdf_set_widget_field_value(fz_context *ctx, pdf_annot *widget, pdf_document *doc, const char *value, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_set_field_value(ctx, doc, pdf_annot_obj(ctx, widget), value, 1));
}

const char *mupdf_pdf_annot_author(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(const char *, NULL, pdf_annot_author(ctx, annot));
}

const char *mupdf_pdf_annot_contents(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(const char *, NULL, pdf_annot_contents(ctx, annot));
}

void mupdf_pdf_set_annot_contents(fz_context *ctx, pdf_annot *annot, const char *text, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_contents(ctx, annot, text));
}

void mupdf_pdf_set_annot_author(fz_context *ctx, pdf_annot *annot, const char *author, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_author(ctx, annot, author));
}

void mupdf_pdf_set_annot_line(fz_context *ctx, pdf_annot *annot, fz_point a, fz_point b, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_line(ctx, annot, a, b));
}

void mupdf_pdf_set_annot_rect(fz_context *ctx, pdf_annot *annot, fz_rect rect, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_rect(ctx, annot, rect));
}

fz_rect mupdf_pdf_annot_rect(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_rect, fz_make_rect(0, 0, 0, 0), pdf_annot_rect(ctx, annot));
}

fz_rect mupdf_pdf_bound_annot(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_rect, fz_make_rect(0, 0, 0, 0), pdf_bound_annot(ctx, annot));
}

int mupdf_pdf_annot_flags(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_annot_flags(ctx, annot));
}

int mupdf_pdf_annot_color(fz_context *ctx, pdf_annot *annot, float color[4], mupdf_error_t **errptr)
{
    int n = 0;
    fz_try(ctx)
    {
        pdf_annot_color(ctx, annot, &n, color);
    }
    fz_catch(ctx)
    {
        mupdf_save_error(ctx, errptr);
    }
    return n;
}

int mupdf_pdf_annot_interior_color(fz_context *ctx, pdf_annot *annot, float color[4], mupdf_error_t **errptr)
{
    int n = 0;
    fz_try(ctx)
    {
        pdf_annot_interior_color(ctx, annot, &n, color);
    }
    fz_catch(ctx)
    {
        mupdf_save_error(ctx, errptr);
    }
    return n;
}

float mupdf_pdf_annot_border_width(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(float, 0, pdf_annot_border_width(ctx, annot));
}

enum pdf_border_style mupdf_pdf_annot_border_style(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(enum pdf_border_style, PDF_BORDER_STYLE_SOLID, pdf_annot_border_style(ctx, annot));
}

float mupdf_pdf_annot_opacity(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(float, 1, pdf_annot_opacity(ctx, annot));
}

int mupdf_pdf_annot_quadding(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_annot_quadding(ctx, annot));
}

int mupdf_pdf_annot_quad_point_count(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_annot_quad_point_count(ctx, annot));
}

fz_quad mupdf_pdf_annot_quad_point(fz_context *ctx, pdf_annot *annot, int i, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_quad, fz_make_quad(0, 0, 0, 0, 0, 0, 0, 0), pdf_annot_quad_point(ctx, annot, i));
}

int mupdf_pdf_annot_ink_list_count(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_annot_ink_list_count(ctx, annot));
}

int mupdf_pdf_annot_ink_list_stroke_count(fz_context *ctx, pdf_annot *annot, int i, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_annot_ink_list_stroke_count(ctx, annot, i));
}

/* Same coordinates as pdf_annot_ink_list_stroke_vertex, with one page
 * transform per stroke. The caller already obtained the checked count. */
static void read_ink_stroke(fz_context *ctx, pdf_annot *annot, int i, int count, fz_point *out)
{
    pdf_annot_push_local_xref(ctx, annot);
    fz_try(ctx)
    {
        pdf_obj *list = pdf_dict_get(ctx, pdf_annot_obj(ctx, annot), PDF_NAME(InkList));
        pdf_obj *stroke = pdf_array_get(ctx, list, i);
        fz_matrix ctm;
        if (pdf_array_len(ctx, stroke) / 2 != count)
            fz_throw(ctx, FZ_ERROR_FORMAT, "ink stroke length changed");
        pdf_page_transform(ctx, pdf_annot_page(ctx, annot), NULL, &ctm);
        for (int k = 0; k < count; ++k)
        {
            fz_point point = {pdf_array_get_real(ctx, stroke, 2*k),
                              pdf_array_get_real(ctx, stroke, 2*k+1)};
            out[k] = fz_transform_point(point, ctm);
        }
    }
    fz_always(ctx)
        pdf_annot_pop_local_xref(ctx, annot);
    fz_catch(ctx)
        fz_rethrow(ctx);
}

void mupdf_pdf_read_ink_stroke(fz_context *ctx, pdf_annot *annot, int i, int count, fz_point *out, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(read_ink_stroke(ctx, annot, i, count, out));
}

void mupdf_pdf_set_annot_color(fz_context *ctx, pdf_annot *annot, int n, const float *color, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_color(ctx, annot, n, color));
}

void mupdf_pdf_set_annot_interior_color(fz_context *ctx, pdf_annot *annot, int n, const float *color, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_interior_color(ctx, annot, n, color));
}

void mupdf_pdf_set_annot_flags(fz_context *ctx, pdf_annot *annot, int flags, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_flags(ctx, annot, flags));
}

void mupdf_pdf_set_annot_border_style(fz_context *ctx, pdf_annot *annot, enum pdf_border_style style, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_border_style(ctx, annot, style));
}

void mupdf_pdf_clear_annot_border_dash(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_clear_annot_border_dash(ctx, annot));
}

void mupdf_pdf_add_annot_border_dash_item(fz_context *ctx, pdf_annot *annot, float length, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_add_annot_border_dash_item(ctx, annot, length));
}

void mupdf_pdf_set_annot_opacity(fz_context *ctx, pdf_annot *annot, float opacity, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_opacity(ctx, annot, opacity));
}

void mupdf_pdf_set_annot_quadding(fz_context *ctx, pdf_annot *annot, int q, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_quadding(ctx, annot, q));
}

void mupdf_pdf_set_annot_quad_points(fz_context *ctx, pdf_annot *annot, int n, const fz_quad *qv, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_quad_points(ctx, annot, n, qv));
}

void mupdf_pdf_set_annot_ink_list(fz_context *ctx, pdf_annot *annot, int n, const int *count, const fz_point *v, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_ink_list(ctx, annot, n, count, v));
}

void mupdf_pdf_set_annot_border_width(fz_context *ctx, pdf_annot *annot, float width, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_border_width(ctx, annot, width));
}

void mupdf_pdf_annot_line(fz_context *ctx, pdf_annot *annot, fz_point *a, fz_point *b, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_annot_line(ctx, annot, a, b));
}

void mupdf_pdf_annot_line_ending_styles(fz_context *ctx, pdf_annot *annot, enum pdf_line_ending *start_style, enum pdf_line_ending *end_style, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_annot_line_ending_styles(ctx, annot, start_style, end_style));
}

void mupdf_pdf_set_annot_line_ending_styles(fz_context *ctx, pdf_annot *annot, enum pdf_line_ending start_style, enum pdf_line_ending end_style, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_line_ending_styles(ctx, annot, start_style, end_style));
}

int mupdf_pdf_annot_vertex_count(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_annot_vertex_count(ctx, annot));
}

fz_point mupdf_pdf_annot_vertex(fz_context *ctx, pdf_annot *annot, int i, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_point, fz_make_point(0, 0), pdf_annot_vertex(ctx, annot, i));
}

void mupdf_pdf_set_annot_vertices(fz_context *ctx, pdf_annot *annot, int n, const fz_point *v, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_vertices(ctx, annot, n, v));
}

int mupdf_pdf_annot_has_default_appearance(fz_context *ctx, pdf_annot *annot, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_annot_has_default_appearance(ctx, annot));
}

void mupdf_pdf_annot_default_appearance_unmapped(fz_context *ctx, pdf_annot *annot, char *font_name, int font_name_len, float *size, int *n, float color[4], mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_annot_default_appearance_unmapped(ctx, annot, font_name, font_name_len, size, n, color));
}

void mupdf_pdf_set_annot_default_appearance(fz_context *ctx, pdf_annot *annot, const char *font, float size, int n, const float *color, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_set_annot_default_appearance(ctx, annot, font, size, n, color));
}
