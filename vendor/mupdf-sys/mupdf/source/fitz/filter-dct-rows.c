/* Cove: a large JPEG is read on two threads. The packed values can only be read
 * one after the other, and that is most of the work. So a helper does nothing
 * else, in libjpeg's order and with libjpeg's code, while the thread that wants
 * the picture turns the rows of values that are finished into pixels.
 *
 * Only a few rows are held at a time. Nobody waits for the helper to begin: the
 * rows before are read as ever. It has all of the data in memory and asks no
 * stream for more, as those belong to the other thread. Where the data ends too
 * early it leaves, and the other thread goes on from the very same bit.
 *
 * mcu_rows() and values_to_samples() follow jdcoefct.c of libjpeg-turbo, which
 * is based in part on the work of the Independent JPEG Group. See
 * thirdparty/libjpeg-turbo/README.ijg. */

#include "mupdf/fitz.h"

#include <stdio.h>
#include <stdlib.h>
#include <pthread.h>
#include <dispatch/dispatch.h>

#define JPEG_INTERNALS
#include <jpeglib.h>
#include <jmemsys.h>

#include "filter-dct-rows.h"

/* Blocks of 64 values that are worth a helper, bytes that it must find in
 * memory, rows that are held at a time, and the most room for them. A filter
 * hands over 32 KB at most, so with more than that all of the file is there. */
#define WORTH_HELPING (1 << 14)
#define WORTH_READING (40 << 10)
#define MOST_ROWS 16
#define MOST_ROOM ((size_t)4 << 20)

int fz_jpegs_on_one_thread;

enum { PICTURE, HELPER, NOBODY };

struct fz_dct_rows
{
	struct jpeg_d_coef_controller coef; /* first, as it takes the place of libjpeg's */
	pthread_mutex_t lock;
	pthread_cond_t changed[2]; /* for the picture, and for the helper */
	int waits[2];
	int users; /* the picture, and the helper until it is done */
	int reader; /* who reads values now */
	int stop;
	unsigned int read, shown, total; /* rows whose values were read, and that are pixels */
	unsigned int wanted; /* rows to be read before the picture is woken */
	unsigned int held; /* rows that there is room for */
	size_t mcus; /* read of the row after those */
	size_t row_blocks;
	JBLOCK *blocks;
	void *room;
	size_t room_size;
	struct jpeg_decompress_struct values; /* a copy, for whoever reads values */
	struct jpeg_error_mgr err;
};

static JBLOCK *
row_of_blocks(fz_dct_rows *rows, unsigned int row)
{
	return rows->blocks + row % rows->held * rows->row_blocks;
}

/* As start_iMCU_row() of libjpeg has it. */
static int
mcu_rows(j_decompress_ptr cinfo, unsigned int row)
{
	jpeg_component_info *comp = cinfo->cur_comp_info[0];
	if (cinfo->comps_in_scan > 1)
		return 1;
	return row + 1 < cinfo->total_iMCU_rows ? comp->v_samp_factor : comp->last_row_height;
}

/* Reads the values of the next row, or returns 0 where the data ends. Called
 * again, it goes on from there. */
static int
read_values(fz_dct_rows *rows)
{
	j_decompress_ptr cinfo = &rows->values;
	size_t count = (size_t)cinfo->MCUs_per_row * mcu_rows(cinfo, rows->read);
	JBLOCK *blocks = row_of_blocks(rows, rows->read);
	JBLOCKROW mcu[D_MAX_BLOCKS_IN_MCU];
	int i, n = cinfo->blocks_in_MCU;

	for (; rows->mcus < count; rows->mcus++)
	{
		for (i = 0; i < n; i++)
			mcu[i] = &blocks[rows->mcus * n + i];
		memset(mcu[0], 0, n * sizeof(JBLOCK));
		if (!cinfo->entropy->decode_mcu(cinfo, mcu))
			return 0;
	}
	rows->mcus = 0;
	return 1;
}

/* The part of libjpeg's decompress_onepass() that makes the samples. */
static void
values_to_samples(j_decompress_ptr cinfo, JBLOCK *block, JSAMPIMAGE samples)
{
	unsigned int row = cinfo->output_iMCU_row, x;
	int y, i, v, h, n = mcu_rows(cinfo, row);

	for (y = 0; y < n; y++)
		for (x = 0; x < cinfo->MCUs_per_row; x++)
			for (i = 0; i < cinfo->comps_in_scan; i++)
			{
				jpeg_component_info *comp = cinfo->cur_comp_info[i];
				inverse_DCT_method_ptr inverse_DCT = cinfo->idct->inverse_DCT[comp->component_index];
				int width = x + 1 < cinfo->MCUs_per_row ? comp->MCU_width : comp->last_col_width;
				JSAMPARRAY out = samples[comp->component_index] + y * comp->DCT_h_scaled_size;

				for (v = 0; v < comp->MCU_height; v++)
				{
					if (row + 1 < cinfo->total_iMCU_rows || y + v < comp->last_row_height)
						for (h = 0; h < width; h++)
							inverse_DCT(cinfo, comp, block[h], out, x * comp->MCU_sample_width + h * comp->DCT_h_scaled_size);
					block += comp->MCU_width;
					out += comp->DCT_h_scaled_size;
				}
			}
}

static void
wait_as(fz_dct_rows *rows, int who)
{
	rows->waits[who] = 1;
	pthread_cond_wait(&rows->changed[who], &rows->lock);
	rows->waits[who] = 0;
}

static void
wake(fz_dct_rows *rows, int who)
{
	if (rows->waits[who])
		pthread_cond_signal(&rows->changed[who]);
}

/* Takes the place of decompress_onepass(). Whoever has to wait does so until
 * half of the rows are ready, not for each. */
static int
next_row(j_decompress_ptr cinfo, JSAMPIMAGE samples)
{
	fz_dct_rows *rows = (fz_dct_rows *)cinfo->coef;
	int more = 1;

	pthread_mutex_lock(&rows->lock);
	if (rows->read == rows->shown)
	{
		rows->wanted = (unsigned int)fz_minz(rows->shown + rows->held / 2, rows->total);
		while (rows->reader == HELPER && rows->read < rows->wanted)
			wait_as(rows, PICTURE);
		if (rows->read == rows->shown)
		{
			rows->reader = PICTURE;
			pthread_mutex_unlock(&rows->lock);
			more = read_values(rows);
			pthread_mutex_lock(&rows->lock);
			rows->reader = NOBODY;
			rows->read += more;
			wake(rows, HELPER);
		}
	}
	pthread_mutex_unlock(&rows->lock);
	if (!more)
		return JPEG_SUSPENDED;

	values_to_samples(cinfo, row_of_blocks(rows, rows->shown), samples);

	pthread_mutex_lock(&rows->lock);
	rows->shown++;
	if (rows->read - rows->shown <= rows->held / 2)
		wake(rows, HELPER);
	pthread_mutex_unlock(&rows->lock);
	cinfo->input_iMCU_row++;
	return ++cinfo->output_iMCU_row < cinfo->total_iMCU_rows ? JPEG_ROW_COMPLETED : JPEG_SCAN_COMPLETED;
}

static boolean
no_more_data(j_decompress_ptr cinfo)
{
	return FALSE;
}

/* The lock is held, and given up. */
static void
leave(fz_dct_rows *rows)
{
	int users = --rows->users;
	pthread_mutex_unlock(&rows->lock);
	if (users > 0)
		return;
	pthread_cond_destroy(&rows->changed[PICTURE]);
	pthread_cond_destroy(&rows->changed[HELPER]);
	pthread_mutex_destroy(&rows->lock);
	free(rows);
}

/* Nothing that decode_mcu() calls for a baseline picture raises an error of
 * libjpeg, so nothing here can jump out into the other thread's stack. */
static void
help(void *rows_)
{
	fz_dct_rows *rows = rows_;
	int more = 1;

	pthread_mutex_lock(&rows->lock);
	while (rows->reader == PICTURE && !rows->stop)
		wait_as(rows, HELPER);
	if (!rows->stop)
	{
		struct jpeg_source_mgr *src = rows->values.src;
		boolean (*fill)(j_decompress_ptr) = src->fill_input_buffer;

		rows->reader = HELPER;
		src->fill_input_buffer = no_more_data;
		while (more && !rows->stop && rows->read < rows->total)
		{
			if (rows->read - rows->shown == rows->held)
				while (rows->read - rows->shown > rows->held / 2 && !rows->stop)
					wait_as(rows, HELPER);
			else
			{
				pthread_mutex_unlock(&rows->lock);
				more = read_values(rows);
				pthread_mutex_lock(&rows->lock);
				rows->read += more;
				if (rows->read >= rows->wanted)
					wake(rows, PICTURE);
			}
		}
		src->fill_input_buffer = fill;
		rows->reader = NOBODY;
		wake(rows, PICTURE);
	}
	leave(rows);
}

/* Whether 0xFF 0xFF 0x00 is anywhere in the data, which no valid file has.
 * libjpeg reads it in two ways: what comes out depends on how many bits it had
 * taken ahead, so only the same code gives the same picture. */
static int
is_ambiguous(const unsigned char *data, size_t len)
{
	unsigned char found = 0;
	size_t i;
	for (i = 0; i + 2 < len; i++)
		found |= ((data[i] & data[i + 1]) == 0xFF) & (data[i + 2] == 0);
	return found;
}

fz_dct_rows *
fz_new_dct_rows(j_decompress_ptr cinfo)
{
	size_t row_blocks = (size_t)cinfo->MCUs_per_row * cinfo->blocks_in_MCU * mcu_rows(cinfo, 0);
	size_t held = fz_minz(fz_minz(MOST_ROOM / (row_blocks * sizeof(JBLOCK)), MOST_ROWS), cinfo->total_iMCU_rows);
	fz_dct_rows *rows;

	/* A picture of several scans is held whole by libjpeg, and its values are
	 * read differently. */
	if (fz_jpegs_on_one_thread || cinfo->coef->coef_arrays || cinfo->progressive_mode || cinfo->arith_code ||
		cinfo->master->lossless || cinfo->data_precision != 8 || held < 4 ||
		row_blocks * cinfo->total_iMCU_rows < WORTH_HELPING || cinfo->src->bytes_in_buffer < WORTH_READING)
		return NULL;

	/* Not from the pool of `ctx`, as the helper may be the last to need it. */
	rows = calloc(1, sizeof *rows);
	if (!rows)
		return NULL;
	rows->room_size = (JPEG_LARGE_TABLES + held * row_blocks) * sizeof(JBLOCK);
	rows->room = jpeg_get_large((j_common_ptr)cinfo, rows->room_size);
	if (!rows->room)
	{
		free(rows);
		return NULL;
	}
	rows->blocks = (JBLOCK *)rows->room + JPEG_LARGE_TABLES;
	rows->coef = *cinfo->coef;
	rows->coef.decompress_data = next_row;
	rows->held = (unsigned int)held;
	rows->row_blocks = row_blocks;
	rows->total = cinfo->total_iMCU_rows;
	rows->err = *cinfo->err;
	rows->values = *cinfo;
	rows->values.err = &rows->err;
	if (!is_ambiguous(cinfo->src->next_input_byte, cinfo->src->bytes_in_buffer))
		jpeg_read_large(&rows->values, rows->room);
	rows->users = 2;
	rows->reader = NOBODY;
	pthread_mutex_init(&rows->lock, NULL);
	pthread_cond_init(&rows->changed[PICTURE], NULL);
	pthread_cond_init(&rows->changed[HELPER], NULL);
	cinfo->coef = &rows->coef;
	dispatch_async_f(dispatch_get_global_queue(QOS_CLASS_USER_INTERACTIVE, 0), rows, help);
	return rows;
}

void
fz_stop_dct_rows(fz_dct_rows *rows)
{
	if (!rows)
		return;
	pthread_mutex_lock(&rows->lock);
	rows->stop = 1;
	wake(rows, HELPER);
	while (rows->reader == HELPER)
		wait_as(rows, PICTURE);
	pthread_mutex_unlock(&rows->lock);
}

void
fz_drop_dct_rows(j_decompress_ptr cinfo, fz_dct_rows *rows)
{
	if (!rows)
		return;
	fz_stop_dct_rows(rows);
	jpeg_free_large((j_common_ptr)cinfo, rows->room, rows->room_size);
	pthread_mutex_lock(&rows->lock);
	leave(rows);
}
