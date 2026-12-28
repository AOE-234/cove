#ifndef COVE_METAL_PS4_INTERNAL_H
#define COVE_METAL_PS4_INTERNAL_H

#ifndef __METAL_VERSION__
#include "cove_metal.h"
#include <stdint.h>
#else
#include <metal_stdlib>
using namespace metal;
#endif

/* ============================================================================
 * Shared ABI between C compiler, Obj-C host shim, and Metal 2.4 compute kernels
 * ============================================================================ */

#define COVE_PS4_MAX_REGS        64
#define COVE_PS4_FAST_REGS       16
#define COVE_PS4_MAX_IO          16
#define COVE_PS4_MAX_LOOP_DEPTH   8
#define COVE_PS4_MAX_STATE_REGS   4
#define COVE_PS4_MAX_TEMPLATES   16
#define COVE_PS4_MAX_TMPL_PARAMS  4

/* Flat register-bytecode opcodes (typed at compile time!). */
enum {
    IR_NOP = 0,
    IR_RET,

    /* Constants & Moves */
    IR_MOV,          /* r[dst] = r[src1] */
    IR_LOAD_IMM,     /* r[dst] = imm (raw 32-bit int/float/bool) */

    /* Conversions */
    IR_CVI_F,        /* r[dst].i = ps_f2i(r[src1].f) */
    IR_CVR_I,        /* r[dst].f = (float)r[src1].i */

    /* Integer Arithmetic (32-bit two's complement, UB-free) */
    IR_ADD_I,
    IR_ADD_I_IMM,    /* r[dst].i = r[src1].i + (int)imm */
    IR_SUB_I,
    IR_MUL_I,
    IR_MUL_I_IMM,    /* r[dst].i = r[src1].i * (int)imm */
    IR_IDIV_I,
    IR_MOD_I,
    IR_MOD_I_IMM,    /* r[dst].i = ps_mod(r[src1].i, (int)imm) */
    IR_NEG_I,
    IR_ABS_I,
    IR_AND_I,
    IR_AND_I_IMM,    /* r[dst].i = r[src1].i & (int)imm */
    IR_OR_I,
    IR_XOR_I,
    IR_NOT_I,
    IR_BITSHIFT_I,

    /* Real Arithmetic (IEEE-754 float with MuPDF NaN->1.0 & FLT_MAX clamping) */
    IR_ADD_F,
    IR_ADD_F_IMM,    /* r[dst].f = sanitize(r[src1].f + as_float(imm)) */
    IR_SUB_F,
    IR_SUB_F_IMM,    /* r[dst].f = sanitize(r[src1].f - as_float(imm)) */
    IR_MUL_F,
    IR_MUL_F_IMM,    /* r[dst].f = sanitize(r[src1].f * as_float(imm)) */
    IR_DIV_F,
    IR_DIV_F_IMM,    /* r[dst].f = ps_div(r[src1].f, as_float(imm)) */
    IR_NEG_F,
    IR_ABS_F,
    IR_CEIL_F,
    IR_FLOOR_F,
    IR_ROUND_F,
    IR_TRUNC_F,
    IR_SQRT_F,
    IR_EXP_F,
    IR_LN_F,
    IR_LOG_F,
    IR_SIN_F,        /* degrees: sin(r[src1].f / 57.2957795f) */
    IR_COS_F,        /* degrees: cos(r[src1].f / 57.2957795f) */
    IR_ATAN_F,       /* degrees [0,360): atan2(r[src1].f, r[src2].f) * 57.2957795f */

    /* Comparisons -> bool (0/1) in r[dst] */
    IR_EQ_I,
    IR_NE_I,
    IR_LT_I,
    IR_LE_I,
    IR_GT_I,
    IR_GE_I,
    IR_LT_I_IMM,
    IR_GE_I_IMM,

    IR_EQ_F,
    IR_NE_F,
    IR_LT_F,
    IR_LE_F,
    IR_GT_F,
    IR_GE_F,
    IR_LT_F_IMM,
    IR_LE_F_IMM,
    IR_GT_F_IMM,
    IR_GE_F_IMM,

    /* Boolean ops */
    IR_AND_B,
    IR_OR_B,
    IR_XOR_B,
    IR_NOT_B,

    /* Structured control flow */
    IR_JZ,           /* if (r[src1] == 0) pc = imm */
    IR_JMP,          /* pc = imm */

    /* Rolled exact-repeat loop (identical canonical body repeated `imm` times) */
    IR_LOOP_BEGIN,   /* dst = meta_index (0xFF if no cycle accel), imm = count */
    IR_LOOP_END,     /* imm = matching IR_LOOP_BEGIN pc */

    /* Parameterized-block table loop (N consecutive segments from <= 16 templates) */
    IR_PARAM_LOOP,   /* dst = param_loop_index, imm = step_count */
    IR_LOAD_PARAM,   /* r[dst] = current_param[src1] (src1 in 0..3) */

    IR_OP_COUNT
};

/* Compact 8-byte instruction (naturally 8-byte aligned for GPU constant/device cache). */
typedef struct {
    uint8_t  op;
    uint8_t  dst;
    uint8_t  src1;
    uint8_t  src2;
    uint32_t imm;
} cove_ir_inst_t;

/* Exact-bit Brent cycle acceleration metadata for a pure rolled loop. */
typedef struct {
    uint32_t num_state_regs;                    /* 1..4 */
    uint8_t  state_regs[COVE_PS4_MAX_STATE_REGS];
    uint8_t  has_counter;                       /* 1 if loop updates a pure additive counter */
    uint8_t  counter_reg;
    uint8_t  counter_is_float;                  /* 0 = int32, 1 = float32 */
    uint8_t  _pad;
} cove_loop_meta_t;

/* One step in a parameterized-block loop (compact 16 bytes -> 1.6 MB for 100K steps). */
typedef struct {
    uint32_t tmpl_id;
    uint32_t p0;
    uint32_t p1;
    uint32_t p2;
} cove_param_step_t;

/* Metadata for one parameterized-block loop (supports up to 16 templates). */
typedef struct {
    uint32_t step_offset;
    uint32_t step_count;
    uint32_t template_count;
    uint32_t _pad;
    uint32_t tmpl_pc[COVE_PS4_MAX_TEMPLATES];   /* Start PC of each template body */
    uint32_t tmpl_len[COVE_PS4_MAX_TEMPLATES];  /* Instruction length of each template body */
} cove_param_loop_meta_t;

/* GPU uniform buffer for PS4 shading dispatch. */
typedef struct {
    uint32_t width;
    uint32_t height;
    uint32_t stride_bytes;
    uint32_t pix_format;       /* 3 = RGB24, 4 = RGBA8 */
    uint32_t colorspace;       /* 0 = RGB, 1 = Gray, 2 = CMYK */
    uint32_t supersample;      /* 1, 2, or 4 */
    uint32_t m;                /* input count (typically 2) */
    uint32_t n;                /* output count (1, 3, or 4) */
    uint32_t inst_count;
    uint32_t max_regs;
    uint32_t clip_to_domain;
    uint32_t use_bg;
    uint32_t bg_r, bg_g, bg_b;
    uint32_t disable_cycle_accel;
    /* Split double->float+float (hi+lo) for double-precision affine pixel->domain mapping on Metal 2.4! */
    float    inv_a_hi, inv_a_lo;
    float    inv_b_hi, inv_b_lo;
    float    inv_c_hi, inv_c_lo;
    float    inv_d_hi, inv_d_lo;
    float    inv_e_hi, inv_e_lo;
    float    inv_f_hi, inv_f_lo;
    float    shade_dom[4];     /* [x0, x1, y0, y1] */
    float    fn_dom[COVE_PS4_MAX_IO * 2];
    float    fn_rng[COVE_PS4_MAX_IO * 2];
    uint8_t  out_regs[COVE_PS4_MAX_IO];
} cove_ps4_gpu_uniforms_t;

/* GPU uniforms for Engine 2A (coverage of crowded paths). */
typedef struct {
    uint32_t width;
    uint32_t height;
    uint32_t fill_rule;        /* 0 = nonzero, 1 = evenodd */
    uint32_t subrows;          /* 8 or 16 */
    uint32_t seg_count;
    uint32_t tiles_x;
    uint32_t max_bin_entries;
} cove_hairline_gpu_uniforms_t;

/* Compact pre-oriented segment for GPU rasterizer (y0 < y1, dir = +1 or -1). */
typedef struct {
    float   x0, y0;
    float   x1, y1;
    float   dx_dy;             /* (x1 - x0) / (y1 - y0) */
    int32_t dir;               /* +1 if original y0 < y1, -1 if original y0 > y1 */
} cove_gpu_edge_t;

/* The part of an edge in one row of tiles, in pixels from the corner of a tile
 * (zero indirect gather in Pass 3!). */
typedef struct {
    float x;                   /* at y0 */
    float y0, y1;              /* y1 is negative for an edge that goes up */
    float dx_dy;
} cove_tile_edge_t;

/* GPU uniforms for the visible triangles of a mesh. */
typedef struct {
    uint32_t rows, per_row, stride, coordinate_bytes, width, height;
    float    x[3], y[3]; /* from numbers in the file to 1/256 pixel */
} cove_lattice_uniforms_t;

#ifndef __METAL_VERSION__

/* A part of a table loop that small exact numbers are enough for, see cove_metal_ps4_ranges.c. */
#define COVE_PS4_MAX_RUNS 6

typedef struct {
    uint32_t end;                               /* steps before this one */
    uint32_t modulus;                           /* floats and remainders by this; 0: 16-bit integers */
    uint32_t remainders;                        /* registers that then hold a remainder, maybe below zero */
    uint32_t templates;                         /* the ones in use, without copies of others */
    uint32_t id_bits;                           /* a packed step: the template, then the numbers it takes */
    uint32_t bits[3];
    int32_t  least[3];                          /* which is taken off them */
} cove_range_run_t;

typedef struct {
    uint32_t count;                             /* 0 if the loop is not like that */
    uint32_t live;                              /* registers kept from step to step */
    uint32_t most[8];                           /* and their largest value at any time; the least is 0 */
    uint32_t decisive;                          /* the lowest bits that decide those of them, all set */
    cove_range_run_t runs[COVE_PS4_MAX_RUNS];
} cove_range_plan_t;

struct cove_ps4_program {
    int                     m;
    int                     n;
    float                   domain[COVE_PS4_MAX_IO * 2];
    float                   range[COVE_PS4_MAX_IO * 2];
    uint8_t                 out_regs[COVE_PS4_MAX_IO];
    uint32_t                max_regs;

    cove_ir_inst_t         *insts;
    uint32_t                inst_count;

    cove_loop_meta_t       *loop_metas;
    uint32_t                loop_meta_count;

    cove_param_loop_meta_t *param_loops;
    uint32_t                param_loop_count;
    cove_param_step_t      *param_steps;
    uint32_t                param_step_count;
    cove_range_plan_t       ranges;
    uint32_t               *packed_steps;       /* as many as steps, if there are ranges */

    uint64_t                ir_hash;
    uint64_t                estimated_ops_per_pixel;
};

/* `packed` gets one word a step. */
int cove_ps4_plan_ranges(const cove_ps4_program_t *prog, uint32_t loop_pc, uint32_t main_end, cove_range_plan_t *plan, uint32_t *packed);

/* The registers an instruction reads and writes. */
void cove_ps4_inst_masks(const cove_ir_inst_t *ins, uint64_t *reads, uint64_t *writes);

/* Generate clean Metal Shading Language source code for a compiled PS4 program.
 * mode_points: 0 = 2D shading kernel (writes RGB24/RGBA8), 1 = 1D point-eval kernel (writes float[]).
 * out_vec4: if non-NULL, set to how many adjacent pixels each thread of the shading kernel processes, or 0 for one.
 * Returns malloc'd NUL-terminated string (caller frees), or NULL on failure. */
char *cove_ps4_generate_msl(const cove_ps4_program_t *prog, int mode_points, int disable_cycle_accel, int *out_vec4);

#endif /* !__METAL_VERSION__ */

#endif /* COVE_METAL_PS4_INTERNAL_H */
