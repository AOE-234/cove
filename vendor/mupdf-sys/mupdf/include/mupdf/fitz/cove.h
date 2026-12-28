#ifndef MUPDF_FITZ_COVE_H
#define MUPDF_FITZ_COVE_H

#include "mupdf/fitz/system.h"
#include "mupdf/fitz/context.h"
#include "mupdf/fitz/display-list.h"
#include "mupdf/fitz/geometry.h"
#include "mupdf/fitz/path.h"
#include "mupdf/fitz/stream.h"

/* Cove: drawing some marks straight to the pixels they will have, for a page
 * drawn once at one size (`mupdf_page_to_display_list_for`). Without a target
 * in the context, which is how the window draws, nothing here is used.
 *
 * Each function either draws the whole mark and returns 1, or returns 0, and
 * then MuPDF draws the mark as it always does. */

/* A calculator function (ISO 32000, 7.10.5) of two numbers. */
typedef struct
{
	const unsigned char *source;
	size_t length;
	int outputs;
	double domain[4]; /* x0 x1 y0 y1 */
	double range[2 * FZ_MAX_COLORS];
} fz_cove_function;

/* An image compressed with nothing but Flate, upright and drawn smaller. */
typedef struct
{
	const unsigned char *data;
	size_t length;
	int width, height, components, bits;
	int predictor; /* as in /DecodeParms, whose other numbers are the image's */
	const float *decode; /* a pair for each component */
	double x0, x1, y0, y1; /* where its left, right, top and bottom edge go */
} fz_cove_image;

/* A mesh shading, compressed with nothing but Flate, in the words of its
 * dictionary. */
typedef struct
{
	int type;
	const unsigned char *data;
	size_t length;
	int per_row, bits_flag, bits_coordinate, bits_component;
	const double *decode;
	int pairs; /* in `decode` */
	double to_pixels[6];
} fz_cove_mesh;

/* A shading for a scene: function-based (`function`, `matrix`, and its domain
 * x0 x1 y0 y1 in `numbers`), or axial or radial (256 samples of its function
 * `stride` apart, and both ends as x y radius). */
typedef struct
{
	int type;
	int outputs;
	const fz_cove_function *function;
	double matrix[6];
	const float *samples;
	int stride;
	int extend[2];
	double numbers[6];
} fz_cove_shading;

/* Forms and patterns taken down operator by operator. */
typedef struct fz_cove_scene fz_cove_scene;

typedef enum
{
	FZ_COVE_BEGIN_FORM, /* number, bbox, group, isolated, knockout: gives the form, or FZ_COVE_NEW */
	FZ_COVE_BEGIN_CELL, /* number, bbox, colored: the same for a pattern's cell */
	FZ_COVE_END_FORM, /* gives the form */
	FZ_COVE_PATTERN, /* cell, matrix, steps, colored: gives the pattern */
	FZ_COVE_PLACE, /* form, matrix */
	FZ_COVE_SAVE,
	FZ_COVE_RESTORE,
	FZ_COVE_CONCAT, /* matrix */
	FZ_COVE_WIDTH,
	FZ_COVE_CAP,
	FZ_COVE_JOIN,
	FZ_COVE_MITER,
	FZ_COVE_DASH, /* phase, lengths */
	FZ_COVE_FILL_COLOR, /* red green blue */
	FZ_COVE_STROKE_COLOR,
	FZ_COVE_FILL_PATTERN, /* pattern, red green blue */
	FZ_COVE_STROKE_PATTERN,
	FZ_COVE_FILL_SHADING, /* shading, matrix */
	FZ_COVE_STROKE_SHADING,
	FZ_COVE_FILL_ALPHA,
	FZ_COVE_STROKE_ALPHA,
	FZ_COVE_BLEND, /* an fz_blendmode */
	FZ_COVE_MASK, /* nothing, or form, luminosity, matrix */
	FZ_COVE_MOVE,
	FZ_COVE_LINE,
	FZ_COVE_CURVE, /* two or three points */
	FZ_COVE_CLOSE,
	FZ_COVE_CLIP, /* 1 non-zero, 2 even-odd */
	FZ_COVE_PAINT, /* fill: none, 1 or 2; stroke */
	FZ_COVE_SHADE /* shading */
} fz_cove_step;

enum
{
	FZ_COVE_UNFIT = -1, /* a scene cannot hold this */
	FZ_COVE_NEW = -2 /* the content of the form is wanted */
};

/* A path in pixels: 'm' and 'l' take one of the points, 'c' takes three, and
 * 'h' takes none. */
typedef struct
{
	const char *steps;
	size_t length;
	const double *points;
	size_t numbers;
} fz_cove_path;

/* One of some shapes painted one after the other: opaque, or a clip for all. */
typedef struct
{
	fz_cove_path path;
	int even_odd, clip;
	float color[3];
} fz_cove_sheet;

/* What is on top of them: an axial or radial shading, or finished pixels. */
typedef struct
{
	const fz_cove_shading *shading;
	double to_pixels[6];
	const unsigned char *rgba;
	fz_irect place; /* of the finished pixels, one row right after the other */
} fz_cove_top;

/* How a line is drawn, in the numbers of ISO 32000. */
typedef struct
{
	double width, miter, phase;
	int cap, join, dashes;
	const float *dash;
} fz_cove_pen;

/* Page contents made of nothing but simple marks, of any length. */

typedef struct
{
	const unsigned char *data;
	size_t length;
	int flate; /* compressed with nothing but Flate, or not at all */
} fz_cove_bytes;

/* The part of the graphics state that simple marks use. */
typedef struct
{
	double ctm[6]; /* to pixels */
	int fill_space, line_space; /* 1 gray, 3 RGB, 0 something else */
	float fill[3], line[3];
	double width, miter, phase;
	int cap, join, dashes;
	float dash[32];
	double spacing, word, scale, leading, rise;
} fz_cove_state;

/* The reader that draws what is not simple. All but the last return 0 if they cannot. */
typedef struct
{
	void *reader;
	/* Reads some content as usual. After a 0 all must end. */
	int (*read)(void *reader, const unsigned char *data, size_t length);
	int (*state)(void *reader, fz_cove_state *state);
	/* Calls `glyph` with `font` for each of the 256 codes of one byte. */
	int (*font)(void *reader, const char *name, void *font);
	/* Paints premultiplied pixels, as large as the page. */
	int (*picture)(void *reader, const unsigned char *rgba);
} fz_cove_reader;

typedef struct
{
	/* A function-based shading over `domain` (x0 x1 y0 y1), which `to_pixels`
	 * maps to the pixels. `rgba` holds `w` x `h` premultiplied ones, all clear.
	 * `quick` draws it with short numbers, if it can (0 if not); then only the
	 * pixels that stand out from those beside them are drawn once more. */
	int (*shade)(const fz_cove_function *function, const double domain[4], const double to_pixels[6], int w, int h, unsigned char *rgba, int (*quick)(void *arg), void *arg);
	int (*image)(const fz_cove_image *image, int w, int h, unsigned char *rgba);
	/* How much of each pixel a filled path covers. */
	int (*fill)(const fz_cove_path *path, int even_odd, int w, int h, unsigned char *coverage);
	/* The same for a line along a path that is not in pixels yet. */
	int (*stroke)(const fz_cove_path *path, const double to_pixels[6], const fz_cove_pen *pen, int w, int h, unsigned char *coverage);
	/* What some shapes show together, without seams between them, and under the
	 * last mark in the same clips, if there is one. */
	int (*pile)(const fz_cove_sheet *sheets, int count, const fz_cove_top *top, int w, int h, unsigned char *rgba);
	int (*mesh)(const fz_cove_mesh *mesh, int w, int h, unsigned char *rgba);
	fz_cove_scene *(*new_scene)(void);
	void (*drop_scene)(fz_cove_scene *scene);
	int (*scene_step)(fz_cove_scene *scene, fz_cove_step step, const double *numbers, int count);
	/* Gives the number of the shading, one more each time. */
	int (*scene_shading)(fz_cove_scene *scene, const fz_cove_shading *shading);
	/* How many groups MuPDF would go through to draw a form. */
	double (*scene_work)(const fz_cove_scene *scene, int form);
	int (*scene_draw)(fz_cove_scene *scene, int form, const double to_pixels[6], int w, int h, unsigned char *rgba);
	/* Reads contents, one after the other, on a page of `w` x `h` pixels. 0 if
	 * `read` failed, or the kernel did: then not all marks are there. */
	int (*content)(const fz_cove_bytes *parts, int count, int w, int h, const fz_cove_reader *reader);
	/* The advance and outline of the next code of a font, for a size of 1. The
	 * advance of bytes that are no code is less than -1e8. */
	void (*glyph)(void *font, double advance, const fz_cove_path *outline);
} fz_cove_kernels;

/* Some of a cross-reference table: an array of pdf_xref_entry, and the number
 * of the first. */
typedef struct
{
	const void *entries;
	int start, count;
} fz_cove_table;

/* A page, the node above it, and the closest nodes that have its /MediaBox,
 * /CropBox, /Rotate and /Resources (0 if there is none up to the start). */
typedef struct
{
	unsigned int page, parent;
	unsigned int index;
	unsigned int holders[4];
} fz_cove_found_page;

/* What helps with very large files, on all threads. `table` is an array of
 * pdf_xref_entry. */
typedef struct
{
	/* Walks down a page tree in object streams, from the node `start` to the
	 * page with `skip` others before it. An entry in one table hides those in
	 * the tables after it. 0 if anything on the way is unusual. */
	int (*find_page)(const unsigned char *data, size_t length, const fz_cove_table *tables, int count, int objects, int start, int skip, fz_cove_found_page *found);
	/* Fills the entries not set yet from a cross-reference stream with fields
	 * of these widths. 0 if it does not hold `count` of them. */
	int (*read_table)(const unsigned char *data, size_t length, int flate, const int widths[3], int count, void *table);
	/* Whether all places in a table are possible, and none is 0. */
	int (*check_table)(const void *table, int count, int64_t file_size);
} fz_cove_readers;

/* Set once, before any document is open. */
extern const fz_cove_readers *fz_cove_large_files;

enum
{
	FZ_COVE_KERNEL,
	FZ_COVE_GAVE_UP, /* with some marks drawn already: the page has to be recorded again */
	FZ_COVE_MUPDF
};

typedef struct fz_cove_target
{
	const fz_cove_kernels *kernels;
	double ctm[6]; /* from the space of the display list to pixels */
	fz_irect box; /* the pixels of the page */
	int declined[64]; /* forms that MuPDF draws, by number */
	unsigned int next_declined;
	int finished; /* whether any mark was drawn to finished pixels */
	int pictures; /* made of marks that waited for each other */
	fz_shade *mesh; /* the last large mesh, where it was drawn, and its pixels */
	double mesh_to_pixels[6];
	fz_pixmap *mesh_pixels;
	void *color_jobs; /* dispatch group owned by the page recorder */
	int contents; /* who reads long ones: FZ_COVE_KERNEL at first */
} fz_cove_target;

/* Draws the text and the simple marks of a page's list straight to pixels too,
 * if larger ones were. Takes the list, and gives the one to draw. */
fz_display_list *pdf_cove_draw_loose_marks(fz_context *ctx, fz_display_list *list);

/* The box of a letter in the space of its font, if it was measured before. An
 * empty one is of a letter that was not. */
const fz_rect *fz_cove_known_glyph_box(const fz_font *font, int gid);

/* Whether this is what the font calls itself, by its PostScript name. */
int fz_cove_font_is(fz_context *ctx, fz_font *font, const char *name);

/* Starts to work out how colors, or pictures, in `cs` look on the screen, on
 * another thread. Whoever needs it before it is done waits for it. */
void fz_cove_ready_colors(fz_context *ctx, fz_colorspace *cs, fz_color_params params, int pictures);

/* The size of a list in bytes, without what it refers to. */
size_t fz_cove_list_size(const fz_display_list *list);

/* The number of operators in a path still being made. */
int fz_cove_path_steps(const fz_path *path);

/* All of a stream, if it reads from memory that stays as long as the program. */
const unsigned char *fz_cove_static_data(fz_context *ctx, fz_stream *stm, size_t *len);

#endif
