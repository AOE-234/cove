#include "internal.h"

pdf_obj *mupdf_pdf_clone_obj(fz_context *ctx, pdf_obj *self, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_deep_copy_obj(ctx, self));
}

bool mupdf_pdf_is_indirect(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_indirect(ctx, obj));
}

bool mupdf_pdf_is_null(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_null(ctx, obj));
}

bool mupdf_pdf_is_bool(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_bool(ctx, obj));
}

bool mupdf_pdf_is_int(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_int(ctx, obj));
}

bool mupdf_pdf_is_real(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_real(ctx, obj));
}

bool mupdf_pdf_is_string(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_string(ctx, obj));
}

bool mupdf_pdf_is_name(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_name(ctx, obj));
}

bool mupdf_pdf_is_array(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_array(ctx, obj));
}

bool mupdf_pdf_is_dict(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_dict(ctx, obj));
}

bool mupdf_pdf_is_stream(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_is_stream(ctx, obj));
}

pdf_obj *mupdf_pdf_new_null(void)
{
    return PDF_NULL;
}

pdf_obj *mupdf_pdf_new_bool(bool b)
{
    return b ? PDF_TRUE : PDF_FALSE;
}

pdf_obj *mupdf_pdf_new_int(fz_context *ctx, int i, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_new_int(ctx, i));
}

pdf_obj *mupdf_pdf_new_real(fz_context *ctx, float f, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_new_real(ctx, f));
}

pdf_obj *mupdf_pdf_new_string(fz_context *ctx, const char *s, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_new_text_string(ctx, s));
}

pdf_obj *mupdf_pdf_new_name(fz_context *ctx, const char *name, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_new_name(ctx, name));
}

pdf_obj *mupdf_pdf_new_indirect(fz_context *ctx, pdf_document *pdf, int num, int gen, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_new_indirect(ctx, pdf, num, gen));
}

pdf_obj *mupdf_pdf_new_array(fz_context *ctx, pdf_document *pdf, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_new_array(ctx, pdf, 0));
}

pdf_obj *mupdf_pdf_new_dict(fz_context *ctx, pdf_document *pdf, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_new_dict(ctx, pdf, 0));
}

pdf_obj *mupdf_pdf_obj_from_str(fz_context *ctx, pdf_document *pdf, const char *src, mupdf_error_t **errptr)
{
    pdf_obj *obj = NULL;
    fz_stream *stream = NULL;
    pdf_lexbuf lexbuf;
    pdf_lexbuf_init(ctx, &lexbuf, PDF_LEXBUF_SMALL);
    fz_var(stream);
    fz_try(ctx)
    {
        stream = fz_open_memory(ctx, (const unsigned char *)src, strlen(src));
        obj = pdf_parse_stm_obj(ctx, pdf, stream, &lexbuf);
    }
    fz_always(ctx)
    {
        pdf_lexbuf_fin(ctx, &lexbuf);
        fz_drop_stream(ctx, stream);
    }
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return obj;
}

bool mupdf_pdf_to_bool(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(bool, false, pdf_to_bool(ctx, obj));
}

int mupdf_pdf_to_int(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_to_int(ctx, obj));
}

float mupdf_pdf_to_float(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(float, 0.0, pdf_to_real(ctx, obj));
}

int mupdf_pdf_to_indirect(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_to_num(ctx, obj));
}

const char *mupdf_pdf_to_string(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(const char*, NULL, pdf_to_text_string(ctx, obj));
}

const char *mupdf_pdf_to_name(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(const char*, NULL, pdf_to_name(ctx, obj));
}

const unsigned char *mupdf_pdf_to_bytes(fz_context *ctx, pdf_obj *obj, size_t *len, mupdf_error_t **errptr)
{
    TRY_CATCH(const unsigned char*, NULL, (const unsigned char *)pdf_to_string(ctx, obj, len));
}

pdf_obj *mupdf_pdf_resolve_indirect(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH_KEEP(pdf_resolve_indirect(ctx, obj));
}

int mupdf_pdf_array_len(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_array_len(ctx, obj));
}

pdf_obj *mupdf_pdf_array_get(fz_context *ctx, pdf_obj *obj, int index, mupdf_error_t **errptr)
{
    TRY_CATCH_KEEP(pdf_array_get(ctx, obj, index));
}

void mupdf_pdf_array_put(fz_context *ctx, pdf_obj *self, int i, pdf_obj *item, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_array_put(ctx, self, i, item));
}

void mupdf_pdf_array_push(fz_context *ctx, pdf_obj *self, pdf_obj *item, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_array_push(ctx, self, item));
}

void mupdf_pdf_array_delete(fz_context *ctx, pdf_obj *self, int i, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_array_delete(ctx, self, i));
}

pdf_obj *mupdf_pdf_copy_array(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_copy_array(ctx, obj));
}

int mupdf_pdf_dict_len(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(int, 0, pdf_dict_len(ctx, obj));
}

pdf_obj *mupdf_pdf_dict_get_key(fz_context *ctx, pdf_obj *obj, int idx, mupdf_error_t **errptr)
{
    TRY_CATCH_KEEP(pdf_dict_get_key(ctx, obj, idx));
}

pdf_obj *mupdf_pdf_dict_get_val(fz_context *ctx, pdf_obj *obj, int idx, mupdf_error_t **errptr)
{
    TRY_CATCH_KEEP(pdf_dict_get_val(ctx, obj, idx));
}

pdf_obj *mupdf_pdf_dict_get(fz_context *ctx, pdf_obj *obj, const char *key, mupdf_error_t **errptr)
{
    TRY_CATCH_KEEP(pdf_dict_gets(ctx, obj, key));
}

pdf_obj *mupdf_pdf_dict_get_inheritable(fz_context *ctx, pdf_obj *obj, const char *key, mupdf_error_t **errptr)
{
    pdf_obj *name = NULL, *value = NULL;
    fz_var(name);
    fz_try(ctx)
    {
        name = pdf_new_name(ctx, key);
        value = pdf_keep_obj(ctx, pdf_dict_get_inheritable(ctx, obj, name));
    }
    fz_always(ctx)
        pdf_drop_obj(ctx, name);
    fz_catch(ctx)
        mupdf_save_error(ctx, errptr);
    return value;
}

void mupdf_pdf_dict_put(fz_context *ctx, pdf_obj *self, const char *key, pdf_obj *value, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_dict_puts(ctx, self, key, value));
}

void mupdf_pdf_dict_delete(fz_context *ctx, pdf_obj *self, const char *key, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_dict_dels(ctx, self, key));
}

pdf_obj *mupdf_pdf_copy_dict(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(pdf_obj*, NULL, pdf_copy_dict(ctx, obj));
}

fz_buffer *mupdf_pdf_read_stream(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_buffer*, NULL, pdf_load_stream(ctx, obj));
}

/* As mupdf_pdf_read_stream, but data that breaks off is an error, not an end. */
fz_buffer *mupdf_pdf_read_sound_stream(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    fz_stream *stm = NULL;
    fz_buffer *buf = NULL;
    fz_var(stm);
    fz_var(buf);
    fz_try(ctx)
    {
        stm = pdf_open_stream(ctx, obj);
        buf = fz_read_all(ctx, stm, 1024);
        if (stm->error)
            fz_throw(ctx, FZ_ERROR_FORMAT, "the data of a stream breaks off");
    }
    fz_always(ctx)
        fz_drop_stream(ctx, stm);
    fz_catch(ctx)
    {
        fz_drop_buffer(ctx, buf);
        buf = NULL;
        mupdf_save_error(ctx, errptr);
    }
    return buf;
}

fz_buffer *mupdf_pdf_read_raw_stream(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH(fz_buffer*, NULL, pdf_load_raw_stream(ctx, obj));
}

/* The document the object belongs to. */
static pdf_document *document_of(fz_context *ctx, pdf_obj *obj)
{
    pdf_document *pdf = pdf_get_bound_document(ctx, obj);
    if (!pdf)
        fz_throw(ctx, FZ_ERROR_ARGUMENT, "object not bound to document");
    return pdf;
}

void mupdf_pdf_write_object(fz_context *ctx, pdf_obj *self, pdf_obj *obj, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_update_object(ctx, document_of(ctx, self), pdf_to_num(ctx, self), obj));
}

void mupdf_pdf_write_stream_buffer(fz_context *ctx, pdf_obj *obj, fz_buffer *buf, int compressed, mupdf_error_t **errptr)
{
    TRY_CATCH_VOID(pdf_update_stream(ctx, document_of(ctx, obj), obj, buf, compressed));
}

/* fz_free frees the text. */
char *mupdf_pdf_obj_to_string(fz_context *ctx, pdf_obj *obj, mupdf_error_t **errptr)
{
    size_t n;
    TRY_CATCH(char*, NULL, pdf_sprint_obj(ctx, NULL, 0, &n, obj, 1, 0));
}
