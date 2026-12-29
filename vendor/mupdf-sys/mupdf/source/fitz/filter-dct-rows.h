#ifndef FILTER_DCT_ROWS_H
#define FILTER_DCT_ROWS_H

/* Cove: reads a large JPEG on two threads, see filter-dct-rows.c. */
typedef struct fz_dct_rows fz_dct_rows;

/* Set only by tests, to compare both ways. */
extern int fz_jpegs_on_one_thread;

/* To be called after jpeg_start_decompress. Returns NULL if libjpeg is to read
 * the picture as it always does. */
fz_dct_rows *fz_new_dct_rows(j_decompress_ptr cinfo);

/* No other thread uses `cinfo` afterwards. The rest can still be read. */
void fz_stop_dct_rows(fz_dct_rows *rows);

void fz_drop_dct_rows(j_decompress_ptr cinfo, fz_dct_rows *rows);

#endif
