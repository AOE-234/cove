/* Cove: the font files of a page, unpacked on other cores while this one reads
 * the page. A font file can hold thousands of letters, and unpacking a few of
 * them one after the other often took longer than all the rest. */

#include "mupdf/fitz.h"
#include "mupdf/pdf.h"

#include "pdf-cove.h"

#include <dispatch/dispatch.h>
#include <string.h>
#include <zlib.h>

/* Fonts of a page that are looked at, and the compressed bytes that are worth
 * waking another core for. */
#define MOST_FONTS 64
#define WORTH_WAKING 6000

typedef struct
{
	const unsigned char *packed;
	size_t packed_len;
	unsigned char *data; /* NULL if there is no memory or anything is odd */
	size_t len, cap;
	dispatch_group_t done;
	fz_buffer *buffer; /* the data, once a font asked for it */
} font_file;

struct pdf_cove_fonts
{
	fz_context *ctx;
	int stop; /* nobody waits any longer */
	int count;
	font_file file[MOST_FONTS];
};

/* Runs on another thread. Whatever fails is left to the usual way. */
static void
unpack(pdf_cove_fonts *fonts, font_file *file)
{
	fz_context *ctx = fonts->ctx;
	z_stream z = { 0 };
	int code = Z_OK;

	if (inflateInit(&z) != Z_OK)
		return;
	(void)inflateValidate(&z, 0);
	z.next_in = (Bytef *)file->packed;
	z.avail_in = (uInt)file->packed_len;
	while (code == Z_OK && !__atomic_load_n(&fonts->stop, __ATOMIC_RELAXED))
	{
		uInt room;

		if (file->len == file->cap)
		{
			size_t cap = file->cap ? file->cap * 2 : file->packed_len * 3;
			/* Font files hold little that repeats. */
			unsigned char *data = cap / 32 < file->packed_len ? ctx->alloc.realloc(ctx->alloc.user, file->data, cap) : NULL;
			if (!data)
				break;
			file->data = data;
			file->cap = cap;
		}
		/* Not much, as somebody may be waiting for this to stop. */
		room = (uInt)fz_minz(file->cap - file->len, 1 << 16);
		z.next_out = file->data + file->len;
		z.avail_out = room;
		code = inflate(&z, Z_SYNC_FLUSH);
		file->len += room - z.avail_out;
	}
	inflateEnd(&z);
	if (code != Z_STREAM_END || file->len == 0)
	{
		fz_free(ctx, file->data);
		file->data = NULL;
	}
}

static pdf_obj *
font_file_of(fz_context *ctx, pdf_obj *font)
{
	pdf_obj *descriptor = pdf_dict_get(ctx, font, PDF_NAME(FontDescriptor));
	pdf_obj *file;

	if (!descriptor)
		descriptor = pdf_dict_get(ctx, pdf_array_get(ctx, pdf_dict_get(ctx, font, PDF_NAME(DescendantFonts)), 0), PDF_NAME(FontDescriptor));
	file = pdf_dict_get(ctx, descriptor, PDF_NAME(FontFile));
	if (!file)
		file = pdf_dict_get(ctx, descriptor, PDF_NAME(FontFile2));
	return file ? file : pdf_dict_get(ctx, descriptor, PDF_NAME(FontFile3));
}

/* The bytes of a stream that needs nothing but to be unpacked. */
static const unsigned char *
packed_bytes(fz_context *ctx, pdf_document *doc, pdf_obj *stream, size_t *len)
{
	pdf_obj *filter = pdf_dict_get(ctx, stream, PDF_NAME(Filter));

	if (pdf_array_len(ctx, filter) == 1)
		filter = pdf_array_get(ctx, filter, 0);
	if (!pdf_name_eq(ctx, filter, PDF_NAME(FlateDecode)) || pdf_dict_get(ctx, stream, PDF_NAME(DecodeParms)))
		return NULL;
	return pdf_cove_raw_stream(ctx, doc, pdf_to_num(ctx, stream), len);
}

static font_file *
find_file(pdf_cove_fonts *fonts, const unsigned char *packed, size_t len)
{
	int i;
	/* Some programs write the same file again for every font. */
	for (i = 0; i < fonts->count; i++)
		if (fonts->file[i].packed_len == len && (fonts->file[i].packed == packed || !memcmp(fonts->file[i].packed, packed, len)))
			return &fonts->file[i];
	return NULL;
}

void
pdf_cove_unpack_fonts(fz_context *ctx, pdf_document *doc, pdf_obj *resources)
{
	pdf_cove_fonts *fonts;
	pdf_obj *dict;
	int i, n;

	if (!ctx->cove_only_drawing || !ctx->cove_target || doc->cove_fonts)
		return;
	dict = pdf_dict_get(ctx, resources, PDF_NAME(Font));
	n = fz_mini(pdf_dict_len(ctx, dict), MOST_FONTS);
	if (n == 0)
		return;
	doc->cove_fonts = fonts = fz_malloc_struct(ctx, pdf_cove_fonts);
	fonts->ctx = ctx;
	for (i = 0; i < n; i++)
	{
		pdf_obj *font = pdf_dict_get_val(ctx, dict, i);
		font_file *file = &fonts->file[fonts->count];

		if (pdf_cove_font_is_loaded(ctx, font))
			continue;
		file->packed = packed_bytes(ctx, doc, font_file_of(ctx, font), &file->packed_len);
		if (!file->packed || file->packed_len < WORTH_WAKING || file->packed_len > INT_MAX / 32 ||
			find_file(fonts, file->packed, file->packed_len))
			continue;
		file->done = dispatch_group_create();
		fonts->count++;
		dispatch_group_async(file->done, dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), ^{ unpack(fonts, file); });
	}
}

fz_buffer *
pdf_cove_load_font_file(fz_context *ctx, pdf_document *doc, pdf_obj *stream)
{
	pdf_cove_fonts *fonts = doc->cove_fonts;

	if (fonts && fonts->count > 0)
	{
		size_t len;
		const unsigned char *packed = packed_bytes(ctx, doc, stream, &len);
		font_file *file = packed ? find_file(fonts, packed, len) : NULL;

		if (file)
		{
			dispatch_group_wait(file->done, DISPATCH_TIME_FOREVER);
			if (file->data)
			{
				unsigned char *data = file->data;
				file->data = NULL;
				file->buffer = fz_new_buffer_from_data(ctx, data, file->len);
			}
			if (file->buffer)
				return fz_keep_buffer(ctx, file->buffer);
		}
	}
	return pdf_load_stream(ctx, stream);
}

void
pdf_cove_drop_fonts(fz_context *ctx, pdf_document *doc)
{
	pdf_cove_fonts *fonts = doc->cove_fonts;
	int i;

	if (!fonts)
		return;
	__atomic_store_n(&fonts->stop, 1, __ATOMIC_RELAXED);
	for (i = 0; i < fonts->count; i++)
	{
		font_file *file = &fonts->file[i];
		dispatch_group_wait(file->done, DISPATCH_TIME_FOREVER);
		dispatch_release(file->done);
		fz_free(ctx, file->data);
		fz_drop_buffer(ctx, file->buffer);
	}
	fz_free(ctx, fonts);
	doc->cove_fonts = NULL;
}
