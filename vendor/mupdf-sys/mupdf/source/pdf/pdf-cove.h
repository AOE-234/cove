#ifndef PDF_COVE_H
#define PDF_COVE_H

/* Cove: marks drawn straight to pixels, see mupdf/fitz/cove.h. */

/* Takes the function of a function-based shading as it is written, and samples
 * nothing. 0 when the shading needs MuPDF's own way. */
int pdf_cove_load_shade(fz_context *ctx, fz_shade *shade, pdf_obj *dict);

/* Samples the function after all. */
void pdf_sample_function_based_shading(fz_context *ctx, fz_shade *shade, pdf_obj *dict);

/* The bytes of a stream as they are in the file, without a copy. NULL if it is
 * encrypted, changed or not all there, or if the file does not stay in memory. */
const unsigned char *pdf_cove_stream_in_file(fz_context *ctx, pdf_document *doc, int num, size_t *len);

/* The same, but only while there is a target to draw to. */
const unsigned char *pdf_cove_raw_stream(fz_context *ctx, pdf_document *doc, int num, size_t *len);

/* Unpacks the font files that a page may use on other threads, for the next
 * function, until they are dropped. */
typedef struct pdf_cove_fonts pdf_cove_fonts;
void pdf_cove_unpack_fonts(fz_context *ctx, pdf_document *doc, pdf_obj *resources);
fz_buffer *pdf_cove_load_font_file(fz_context *ctx, pdf_document *doc, pdf_obj *stream);
void pdf_cove_drop_fonts(fz_context *ctx, pdf_document *doc);
int pdf_cove_font_is_loaded(fz_context *ctx, pdf_obj *font);

/* Looks for a page on all threads, from a node of the page tree with `skip`
 * pages before it. NULL if that is not possible, or not faster. */
pdf_obj *pdf_cove_find_page(fz_context *ctx, pdf_document *doc, pdf_obj *node, int skip);

/* What the page found last takes from the nodes on the way there, for each key
 * without a value. The next node to look at, or NULL for another page. */
pdf_obj *pdf_cove_page_inherits(fz_context *ctx, pdf_obj *page, pdf_obj * const *keys, pdf_obj **values, int n);

/* pdf_dict_get_inheritable for a page, by way of the above if it can. */
pdf_obj *pdf_cove_page_get_inheritable(fz_context *ctx, pdf_page *page, pdf_obj *key);

/* Adds the entries of a new dictionary as they are read. After the last one,
 * pdf_cove_dict_added makes it what pdf_dict_put would have. */
void pdf_cove_dict_add(fz_context *ctx, pdf_obj *dict, pdf_obj *key, pdf_obj *val);
void pdf_cove_dict_added(fz_context *ctx, pdf_obj *dict);

/* Marks an object on a walk, and says whether it was marked before. The first
 * call makes the marks. */
int pdf_walked_before(fz_context *ctx, pdf_document *doc, pdf_mark_bits **marks, pdf_obj *obj);

/* Reads a cross-reference stream, if it is large and its bytes are at hand. */
int pdf_cove_read_table(fz_context *ctx, pdf_document *doc, pdf_obj *dict, int64_t stm_ofs, const int *widths, int count, pdf_xref_entry *table);

/* Whether the only table of a document is large and has nothing to mend. */
int pdf_cove_check_table(fz_context *ctx, pdf_document *doc);

/* These return 0 when the mark is still to be drawn. */
int pdf_cove_fill_image(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, fz_image *image, fz_matrix ctm, float alpha, fz_color_params params);
int pdf_cove_fill_path(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, const fz_path *path, int even_odd, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params);

/* fz_fill_shade, or the same mark in pixels. */
void pdf_cove_fill_shade(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, fz_shade *shade, fz_matrix ctm, float alpha, fz_color_params params);

/* Draws what is inside a form, or what a pattern paints over `area`, if it is
 * nested deep enough to be worth it. 0 if it is still to be drawn. */
int pdf_cove_run_form(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, pdf_document *doc, pdf_obj *xobj, pdf_obj *resources, fz_matrix ctm, fz_color_params params, int plain);
int pdf_cove_run_pattern(fz_context *ctx, fz_device *dev, fz_default_colorspaces *default_cs, pdf_pattern *pat, fz_rect area, fz_matrix ctm, int n, const float *color, fz_color_params params);

/* A line whose dashes are too small to see waits for others like it. */
int pdf_cove_stroke_path(fz_context *ctx, fz_device *dev, pdf_document *doc, fz_default_colorspaces *default_cs, fz_path *path, fz_stroke_state *stroke, fz_matrix ctm, fz_colorspace *cs, const float *color, float alpha, fz_color_params params);

/* Reads a page's contents, if they are very long, and draws what is simple in
 * them. `read` interprets some of it as usual. 0 if nothing was read. */
typedef void (pdf_cove_read_fn)(fz_context *ctx, pdf_processor *proc, pdf_csi *csi, const unsigned char *data, size_t length);
int pdf_cove_read_contents(fz_context *ctx, pdf_processor *proc, pdf_csi *csi, pdf_obj *contents, pdf_cove_read_fn *read);

/* The state of a processor that draws, as far as simple marks use it. 0 if it
 * is another kind of processor, or if they would not come out as usual. */
int pdf_cove_run_state(fz_context *ctx, pdf_processor *proc, fz_cove_state *state, fz_device **dev);

/* Hands over a path in pixels, if its edges are at least so high, all together. */
typedef int (pdf_cove_path_fn)(fz_context *ctx, void *arg, const fz_cove_path *steps);
int pdf_cove_read_path(fz_context *ctx, const fz_path *path, const double *m, double least, pdf_cove_path_fn *fn, void *arg);

/* The pixels that a mark within `area` can change, and the way to them. */
fz_irect pdf_cove_visible_pixels(fz_context *ctx, fz_device *dev, fz_rect area);
void pdf_cove_to_pixels(fz_context *ctx, double *m, fz_matrix ctm, fz_irect box);

/* Clear premultiplied pixels, and painting them where they are. */
fz_pixmap *pdf_cove_new_pixels(fz_context *ctx, fz_irect box);
void pdf_cove_fill_pixels(fz_context *ctx, fz_device *dev, fz_pixmap *pix, float alpha, fz_color_params params);
void pdf_cove_clip_pixels(fz_context *ctx, fz_device *dev, fz_pixmap *mask, fz_rect scissor);
int pdf_cove_invert(double *to, const double *m);

/* One color, gray or RGB, through a mask. */
fz_pixmap *pdf_cove_color_mask(fz_context *ctx, fz_pixmap *mask, const float *color, int n);

/* Whether colors in `cs` are written to the page as they are. */
int pdf_cove_is_plain(fz_context *ctx, fz_default_colorspaces *default_cs, fz_colorspace *cs);

/* The function of a shading that is not sampled. */
const fz_cove_function *pdf_cove_shade_function(const fz_shade *shade);

/* An axial or radial shading for the kernels. 0 for any other. */
int pdf_cove_read_gradient(fz_context *ctx, fz_default_colorspaces *default_cs, fz_shade *shade, fz_cove_shading *to);

#endif
