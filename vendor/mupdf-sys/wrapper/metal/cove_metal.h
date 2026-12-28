#ifndef COVE_METAL_H
#define COVE_METAL_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ============================================================================
 * Cove Apple Silicon Metal GPU Compute Library (Metal 2.4+ / M1+ / UMA)
 *
 * All functions answer the same way, so that a page is never left half drawn:
 *   - Return 1 on success (pixels written to caller buffer and visible on CPU).
 *   - Return 0 when unsupported / preconditions not met (caller uses CPU fallback).
 *   - Return < 0 on internal/allocation error (clean fallback, never aborts).
 *   - Pixel readback happens synchronously inside every timed call via
 *     MTLResourceStorageModeShared zero-copy Unified Memory.
 *   - Cove embeds its shader library and writes no shader files. macOS manages com.apple.metal.
 * ============================================================================ */

/* Initialize Metal device, command queue, precompiled pipelines, and reusable
 * shared-memory buffer pool. Safe to call multiple times (idempotent, thread-safe).
 * Call once at process startup (before the render clock).
 * Returns 1 if Metal compute is ready, 0 if unavailable. */
int cove_metal_init(void);

/* Release reusable buffers and pipelines (optional at process exit). */
void cove_metal_shutdown(void);

/* Query human-readable GPU device name into buf (returns 1 if initialized). */
int cove_metal_device_info(char *name_buf, size_t name_cap, uint32_t *has_unified_mem);

/* Optional zero-copy Unified Memory allocator (MTLResourceStorageModeShared).
 * Any input or output pointer allocated with cove_metal_alloc_shared() is passed
 * directly to Metal kernels with zero CPU<->GPU copying regardless of byte size.
 * Regular malloc/stack pointers also work seamlessly via the internal buffer pool. */
void *cove_metal_alloc_shared(size_t bytes);
void  cove_metal_free_shared(void *ptr);

/* ----------------------------------------------------------------------------
 * Engine 1: General ISO 32000 §7.10.5 Type 4 PostScript Shading Evaluator
 * ---------------------------------------------------------------------------- */

/* Token types mirroring MuPDF's pdf-function.c psobj layout. */
typedef enum {
    COVE_PS_TOK_BOOL     = 0,
    COVE_PS_TOK_INT      = 1,
    COVE_PS_TOK_REAL     = 2,
    COVE_PS_TOK_OPERATOR = 3,
    COVE_PS_TOK_BLOCK    = 4
} cove_ps4_tok_type_t;

/* Exact ISO 32000 Table 42 operators, in alphabetical order matching MuPDF's PS_OP_*. */
typedef enum {
    COVE_PS_OP_ABS = 0,
    COVE_PS_OP_ADD,
    COVE_PS_OP_AND,
    COVE_PS_OP_ATAN,
    COVE_PS_OP_BITSHIFT,
    COVE_PS_OP_CEILING,
    COVE_PS_OP_COPY,
    COVE_PS_OP_COS,
    COVE_PS_OP_CVI,
    COVE_PS_OP_CVR,
    COVE_PS_OP_DIV,
    COVE_PS_OP_DUP,
    COVE_PS_OP_EQ,
    COVE_PS_OP_EXCH,
    COVE_PS_OP_EXP,
    COVE_PS_OP_FALSE,
    COVE_PS_OP_FLOOR,
    COVE_PS_OP_GE,
    COVE_PS_OP_GT,
    COVE_PS_OP_IDIV,
    COVE_PS_OP_IF,
    COVE_PS_OP_IFELSE,
    COVE_PS_OP_INDEX,
    COVE_PS_OP_LE,
    COVE_PS_OP_LN,
    COVE_PS_OP_LOG,
    COVE_PS_OP_LT,
    COVE_PS_OP_MOD,
    COVE_PS_OP_MUL,
    COVE_PS_OP_NE,
    COVE_PS_OP_NEG,
    COVE_PS_OP_NOT,
    COVE_PS_OP_OR,
    COVE_PS_OP_POP,
    COVE_PS_OP_RETURN,
    COVE_PS_OP_ROLL,
    COVE_PS_OP_ROUND,
    COVE_PS_OP_SIN,
    COVE_PS_OP_SQRT,
    COVE_PS_OP_SUB,
    COVE_PS_OP_TRUE,
    COVE_PS_OP_TRUNCATE,
    COVE_PS_OP_XOR,
    COVE_PS_OP_COUNT
} cove_ps4_op_t;

typedef struct {
    int32_t type; /* cove_ps4_tok_type_t */
    union {
        int32_t b;
        int32_t i;
        float   f;
        int32_t op;
        int32_t block;
    } u;
} cove_ps4_tok_t;

typedef struct cove_ps4_program cove_ps4_program_t;

/* Compile a MuPDF-format psobj array (m inputs, n outputs) into a flat register-bytecode
 * program with canonicalization, exact loop rolling, exact-bit cycle metadata, and
 * parameterized-block compression.
 * domain: [m * 2] (min0, max0, ...), range: [n * 2] (min0, max0, ...).
 * Returns NULL if the program uses unsupported dynamic stack manipulation or fails checks. */
cove_ps4_program_t *cove_ps4_compile_tokens(
    const cove_ps4_tok_t *tokens,
    size_t                token_count,
    int                   m,
    int                   n,
    const float          *domain,
    const float          *range);

/* Parse raw ASCII PostScript calculator text "{ ... }" into a compiled program.
 * Returns NULL on syntax error or unsupported construct. */
cove_ps4_program_t *cove_ps4_compile_text(
    const char  *ps_source,
    size_t       ps_len,
    int          m,
    int          n,
    const float *domain,
    const float *range);

/* Reference scalar ISO 32000 §7.10.5 evaluator directly on raw tokens (for verification). */
int cove_ps4_eval_tokens_ref(
    const cove_ps4_tok_t *tokens,
    size_t                token_count,
    int                   m,
    int                   n,
    const float          *domain,
    const float          *range,
    const float          *in_vals,
    float                *out_vals);

/* Parse ASCII PostScript text into raw token array (caller frees *out_tokens). */
int cove_ps4_parse_text_to_tokens(
    const char      *ps_source,
    size_t           ps_len,
    cove_ps4_tok_t **out_tokens,
    size_t          *out_count);

/* Evaluate compiled program on CPU for a single input point (for testing/fallback). */
int cove_ps4_eval_program_cpu(
    const cove_ps4_program_t *prog,
    const float              *in_vals,
    float                    *out_vals);

/* Inspect compiled program statistics (optional diagnostics). */
typedef struct {
    uint32_t inst_count;
    uint32_t param_count;
    uint32_t template_count;
    uint32_t max_regs;
    uint32_t rolled_loops;
    uint32_t cycle_accel_loops;
    uint64_t estimated_ops_per_pixel;
} cove_ps4_stats_t;

void cove_ps4_get_stats(const cove_ps4_program_t *prog, cove_ps4_stats_t *out_stats);
void cove_ps4_free(cove_ps4_program_t *prog);

typedef enum {
    COVE_PS4_MODE_AUTO     = 0, /* Automatic cost-model selection (bytecode vs runtime MSL) */
    COVE_PS4_MODE_BYTECODE = 1, /* Precompiled Metal register-bytecode kernel (0 ms compile) */
    COVE_PS4_MODE_JIT_MSL  = 2  /* Runtime MSL codegen + in-memory pipeline cache */
} cove_ps4_exec_mode_t;

typedef enum {
    COVE_CS_DEVICE_RGB  = 0, /* 3 outputs (R, G, B) in [0, 1] */
    COVE_CS_DEVICE_GRAY = 1, /* 1 output (G) in [0, 1] -> (G, G, G) */
    COVE_CS_DEVICE_CMYK = 2  /* 4 outputs (C, M, Y, K) -> RGB */
} cove_colorspace_t;

typedef enum {
    COVE_PIX_RGB24 = 3, /* Packed 3 bytes/pixel (R, G, B) */
    COVE_PIX_RGBA8 = 4  /* Packed 4 bytes/pixel (R, G, B, A=255) */
} cove_pix_format_t;

/* Parameters for Type 1 (Function-Based) Shading evaluation on GPU.
 * Maps pixel sample (px, py) to domain (u, v) via affine inverse matrix:
 *   u = inv_mat[0] * px + inv_mat[2] * py + inv_mat[4]
 *   v = inv_mat[1] * px + inv_mat[3] * py + inv_mat[5]
 * Pixels whose domain coordinates fall outside [domain_x0, domain_x1] x [domain_y0, domain_y1]
 * are left untouched unless write_bg != 0. */
typedef struct {
    uint32_t            width;
    uint32_t            height;
    uint32_t            stride_bytes;  /* Row stride in bytes (>= width * pix_format) */
    cove_pix_format_t   pix_format;    /* COVE_PIX_RGB24 or COVE_PIX_RGBA8 */
    cove_colorspace_t   colorspace;
    cove_ps4_exec_mode_t mode;
    uint32_t            supersample;   /* 1 (1x1), 2 (2x2), or 4 (4x4) sub-pixel grid */
    double              inv_mat[6];    /* Pixel -> Domain affine matrix (double for precision) */
    float               domain[4];     /* [x0, x1, y0, y1] shading domain clip */
    uint8_t             clip_to_domain;/* If 1, skip samples outside shading domain */
    uint8_t             use_bg;        /* If 1, write bg_rgb for out-of-domain samples */
    uint8_t             bg_rgb[3];
    uint8_t             bypass_jit_cache; /* For cold-compile benchmarking (0 in production) */
    uint8_t             disable_cycle_accel; /* For A/B benchmarking (0 in production) */
    uint8_t             _pad[2];
} cove_metal_ps4_params_t;

/* Evaluate a compiled Type 4 PS program over an entire shading rectangle on Metal GPU.
 * Writes directly into out_pixels (synchronized before return).
 * Returns 1 on success, 0 if unsupported, < 0 on error. */
int cove_metal_eval_ps4_shading(
    const cove_ps4_program_t       *prog,
    const cove_metal_ps4_params_t  *params,
    uint8_t                        *out_pixels);

/* Raw float output variant (n floats per pixel, for 10,000+ program bit-exact verification).
 * Evaluates prog at count arbitrary (x, y) pairs in inputs[count * m] -> outputs[count * n]. */
int cove_metal_eval_ps4_points(
    const cove_ps4_program_t *prog,
    const float              *inputs,
    float                    *outputs,
    uint32_t                  count,
    cove_ps4_exec_mode_t      mode);

/* ----------------------------------------------------------------------------
 * Engine 2A: How Much of Each Pixel a Crowded Path Covers
 * ---------------------------------------------------------------------------- */

typedef struct {
    float x0, y0;
    float x1, y1;
} cove_metal_segment_t;

/* What is seen of a pixel at some points, and how thick the sheets on it are. */
typedef struct {
    float share;    /* of the points inside */
    float bare;     /* of those under one sheet; by the even-odd rule every sheet
                     * counts, and those that take away count less than 0 */
    float sheets;   /* the mean of the winding there */
    float area;     /* and that over all of the pixel */
} cove_metal_share_t;

/* `segments` are the sides of closed polygons, in pixels. `crossings` is at
 * least the number of 16 x 8 pixel tiles they go through, one by one, and
 * `subrows` (8 or 16) how often the winding is sampled down each pixel.
 * Returns 1 on success, 0 if fallback needed, < 0 on error. */
int cove_metal_cover_path(
    const cove_metal_segment_t *segments,
    uint32_t                    segment_count,
    uint64_t                    crossings,
    uint32_t                    width,
    uint32_t                    height,
    int                         even_odd,
    uint32_t                    subrows,
    cove_metal_share_t         *shares);

/* ----------------------------------------------------------------------------
 * Engine 3: Which Triangle of a Lattice Mesh Is on Top
 * ---------------------------------------------------------------------------- */

/* A lattice mesh (ISO 32000 8.7.4.5.6) as it is in the file, unpacked. Every
 * vertex begins at a whole byte with its two coordinates. */
typedef struct {
    const uint8_t *data;
    uint32_t       rows, per_row;
    uint32_t       stride;            /* bytes from vertex to vertex */
    uint32_t       coordinate_bytes;  /* 1 to 4 */
    double         x[3], y[3];        /* pixel x = x[0] * first + x[1] * second + x[2] */
} cove_metal_lattice_t;

/* Writes to each of w * h pixels the number of the last triangle over its
 * centre, or 0: 2 * (row * per_row + column) + 1 for the half of a cell at its
 * first corner, 1 more for the other one. No vertex may be more than 16384
 * pixels away. Returns 0 if a triangle is too large for it. */
int cove_metal_lattice_top(const cove_metal_lattice_t *mesh, uint32_t w, uint32_t h, uint32_t *top);

#ifdef __cplusplus
}
#endif

#endif /* COVE_METAL_H */
