#include <metal_stdlib>
using namespace metal;

#include "cove_metal_ps4_internal.h"

/* ============================================================================
 * Shared Exact ISO 32000 §7.10.5 Math Helpers (compiled with -fno-fast-math)
 * ============================================================================ */

static inline float ps_san(float x) {
    if (isnan(x)) return 1.0f;
    return clamp(x, -FLT_MAX, FLT_MAX);
}

static inline int ps_f2i(float f) {
    if (isnan(f)) return 0;
    if (f >= 2147483648.0f) return INT_MAX;
    if (f <= -2147483648.0f) return INT_MIN;
    return int(f);
}

static inline int ps_idiv(int a, int b) {
    if (b == 0) return a < 0 ? INT_MIN : INT_MAX;
    if (a == INT_MIN && b == -1) return INT_MAX;
    return a / b;
}

static inline int ps_mod(int a, int b) {
    if (b == 0) return a < 0 ? INT_MIN : INT_MAX;
    if (a == INT_MIN && b == -1) return 0;
    return a % b;
}

static inline int ps_bitshift(int a, int s) {
    if (s > 0 && s < 32) return int(uint(a) << s);
    if (s < 0 && s > -32) return int(uint(a) >> (-s));
    return a;
}

static inline float ps_div(float a, float b) {
    if (fabs(b) >= FLT_EPSILON) return ps_san(a / b);
    return ((a < 0.0f) != (b < 0.0f)) ? -FLT_MAX : FLT_MAX;
}

static inline float ps_round(float r) {
    return ps_san(r >= 0.0f ? floor(r + 0.5f) : ceil(r - 0.5f));
}

static inline float ps_trunc(float r) {
    return ps_san(r >= 0.0f ? floor(r) : ceil(r));
}

static inline float ps_sqrt(float r) {
    return r < 0.0f ? 1.0f : ps_san(precise::sqrt(r));
}

static inline float ps_ln(float r) {
    if (r < 0.0f) return 1.0f;
    if (r == 0.0f) return -FLT_MAX;
    return ps_san(precise::log(r));
}

static inline float ps_log10(float r) {
    if (r < 0.0f) return 1.0f;
    if (r == 0.0f) return -FLT_MAX;
    return ps_san(precise::log10(r));
}

static inline float ps_atan(float num, float den) {
    float m = max(fabs(num), fabs(den));
    if (m > 0x1p60f) { num *= 0x1p-100f; den *= 0x1p-100f; }
    else if (m > 0.0f && m < 0x1p-60f) { num *= 0x1p100f; den *= 0x1p100f; }
    float r = precise::atan2(num, den) * 57.2957795f;
    if (r < 0.0f || (num < 0.0f && den > 0.0f && r == 0.0f)) r += 360.0f;
    return ps_san(r);
}

static inline float ps_exp(float a, float b) {
    if (a == 0.0f) {
        if (b == 0.0f) return 1.0f;
        return b > 0.0f ? 0.0f : FLT_MAX;
    }
    if (a < 0.0f) {
        float fl = floor(b);
        if (fl != b) return 1.0f;
        float p = precise::pow(-a, b);
        return (int(fl) & 1) ? ps_san(-p) : ps_san(p);
    }
    return ps_san(precise::pow(a, b));
}

static inline float dd_affine(float hi_a, float lo_a, float x,
                              float hi_c, float lo_c, float y,
                              float hi_e, float lo_e) {
    float p1 = hi_a * x; float e1 = fma(hi_a, x, -p1) + lo_a * x;
    float p2 = hi_c * y; float e2 = fma(hi_c, y, -p2) + lo_c * y;
    float s = p1 + p2 + hi_e;
    return s + (e1 + e2 + lo_e);
}

/* ============================================================================
 * Engine 1: Precompiled General ISO 32000 Type 4 PS Bytecode Compute Kernels
 * ============================================================================ */

static inline void exec_ir_op(const cove_ir_inst_t ins, thread uint *r, thread const uint *cur_params) {
    uint d = ins.dst, s1 = ins.src1, s2 = ins.src2;
    uint imm = ins.imm;
    switch (ins.op) {
    case IR_NOP: break;
    case IR_MOV:        r[d] = r[s1]; break;
    case IR_LOAD_IMM:   r[d] = imm; break;
    case IR_LOAD_PARAM: r[d] = cur_params[s1]; break;
    case IR_CVI_F:      r[d] = as_type<uint>(ps_f2i(as_type<float>(r[s1]))); break;
    case IR_CVR_I:      r[d] = as_type<uint>(float(int(r[s1]))); break;
    case IR_ADD_I:      r[d] = r[s1] + r[s2]; break;
    case IR_ADD_I_IMM:  r[d] = r[s1] + imm; break;
    case IR_SUB_I:      r[d] = r[s1] - r[s2]; break;
    case IR_MUL_I:      r[d] = r[s1] * r[s2]; break;
    case IR_MUL_I_IMM:  r[d] = r[s1] * imm; break;
    case IR_IDIV_I:     r[d] = as_type<uint>(ps_idiv(int(r[s1]), int(r[s2]))); break;
    case IR_MOD_I:      r[d] = as_type<uint>(ps_mod(int(r[s1]), int(r[s2]))); break;
    case IR_MOD_I_IMM:  r[d] = as_type<uint>(ps_mod(int(r[s1]), int(imm))); break;
    case IR_NEG_I:      r[d] = 0u - r[s1]; break;
    case IR_ABS_I:      { int a = int(r[s1]); r[d] = a < 0 ? (0u - uint(a)) : uint(a); } break;
    case IR_AND_I:      r[d] = r[s1] & r[s2]; break;
    case IR_AND_I_IMM:  r[d] = r[s1] & imm; break;
    case IR_OR_I:       r[d] = r[s1] | r[s2]; break;
    case IR_XOR_I:      r[d] = r[s1] ^ r[s2]; break;
    case IR_NOT_I:      r[d] = ~r[s1]; break;
    case IR_BITSHIFT_I: r[d] = as_type<uint>(ps_bitshift(int(r[s1]), int(r[s2]))); break;
    case IR_ADD_F:      r[d] = as_type<uint>(ps_san(as_type<float>(r[s1]) + as_type<float>(r[s2]))); break;
    case IR_ADD_F_IMM:  r[d] = as_type<uint>(ps_san(as_type<float>(r[s1]) + as_type<float>(imm))); break;
    case IR_SUB_F:      r[d] = as_type<uint>(ps_san(as_type<float>(r[s1]) - as_type<float>(r[s2]))); break;
    case IR_SUB_F_IMM:  r[d] = as_type<uint>(ps_san(as_type<float>(r[s1]) - as_type<float>(imm))); break;
    case IR_MUL_F:      r[d] = as_type<uint>(ps_san(as_type<float>(r[s1]) * as_type<float>(r[s2]))); break;
    case IR_MUL_F_IMM:  r[d] = as_type<uint>(ps_san(as_type<float>(r[s1]) * as_type<float>(imm))); break;
    case IR_DIV_F:      r[d] = as_type<uint>(ps_div(as_type<float>(r[s1]), as_type<float>(r[s2]))); break;
    case IR_DIV_F_IMM:  r[d] = as_type<uint>(ps_div(as_type<float>(r[s1]), as_type<float>(imm))); break;
    case IR_NEG_F:      r[d] = as_type<uint>(ps_san(-as_type<float>(r[s1]))); break;
    case IR_ABS_F:      r[d] = as_type<uint>(ps_san(fabs(as_type<float>(r[s1])))); break;
    case IR_CEIL_F:     r[d] = as_type<uint>(ps_san(ceil(as_type<float>(r[s1])))); break;
    case IR_FLOOR_F:    r[d] = as_type<uint>(ps_san(floor(as_type<float>(r[s1])))); break;
    case IR_ROUND_F:    r[d] = as_type<uint>(ps_round(as_type<float>(r[s1]))); break;
    case IR_TRUNC_F:    r[d] = as_type<uint>(ps_trunc(as_type<float>(r[s1]))); break;
    case IR_SQRT_F:     r[d] = as_type<uint>(ps_sqrt(as_type<float>(r[s1]))); break;
    case IR_EXP_F:      r[d] = as_type<uint>(ps_exp(as_type<float>(r[s1]), as_type<float>(r[s2]))); break;
    case IR_LN_F:       r[d] = as_type<uint>(ps_ln(as_type<float>(r[s1]))); break;
    case IR_LOG_F:      r[d] = as_type<uint>(ps_log10(as_type<float>(r[s1]))); break;
    case IR_SIN_F:      r[d] = as_type<uint>(ps_san(precise::sin(as_type<float>(r[s1]) / 57.2957795f))); break;
    case IR_COS_F:      r[d] = as_type<uint>(ps_san(precise::cos(as_type<float>(r[s1]) / 57.2957795f))); break;
    case IR_ATAN_F:     r[d] = as_type<uint>(ps_atan(as_type<float>(r[s1]), as_type<float>(r[s2]))); break;
    case IR_EQ_I:       r[d] = (r[s1] == r[s2]) ? 1u : 0u; break;
    case IR_NE_I:       r[d] = (r[s1] != r[s2]) ? 1u : 0u; break;
    case IR_LT_I:       r[d] = (int(r[s1]) < int(r[s2])) ? 1u : 0u; break;
    case IR_LE_I:       r[d] = (int(r[s1]) <= int(r[s2])) ? 1u : 0u; break;
    case IR_GT_I:       r[d] = (int(r[s1]) > int(r[s2])) ? 1u : 0u; break;
    case IR_GE_I:       r[d] = (int(r[s1]) >= int(r[s2])) ? 1u : 0u; break;
    case IR_LT_I_IMM:   r[d] = (int(r[s1]) < int(imm)) ? 1u : 0u; break;
    case IR_GE_I_IMM:   r[d] = (int(r[s1]) >= int(imm)) ? 1u : 0u; break;
    case IR_EQ_F:       r[d] = (as_type<float>(r[s1]) == as_type<float>(r[s2])) ? 1u : 0u; break;
    case IR_NE_F:       r[d] = (as_type<float>(r[s1]) != as_type<float>(r[s2])) ? 1u : 0u; break;
    case IR_LT_F:       r[d] = (as_type<float>(r[s1]) < as_type<float>(r[s2])) ? 1u : 0u; break;
    case IR_LE_F:       r[d] = (as_type<float>(r[s1]) <= as_type<float>(r[s2])) ? 1u : 0u; break;
    case IR_GT_F:       r[d] = (as_type<float>(r[s1]) > as_type<float>(r[s2])) ? 1u : 0u; break;
    case IR_GE_F:       r[d] = (as_type<float>(r[s1]) >= as_type<float>(r[s2])) ? 1u : 0u; break;
    case IR_LT_F_IMM:   r[d] = (as_type<float>(r[s1]) < as_type<float>(imm)) ? 1u : 0u; break;
    case IR_LE_F_IMM:   r[d] = (as_type<float>(r[s1]) <= as_type<float>(imm)) ? 1u : 0u; break;
    case IR_GT_F_IMM:   r[d] = (as_type<float>(r[s1]) > as_type<float>(imm)) ? 1u : 0u; break;
    case IR_GE_F_IMM:   r[d] = (as_type<float>(r[s1]) >= as_type<float>(imm)) ? 1u : 0u; break;
    case IR_AND_B:      r[d] = (r[s1] != 0u && r[s2] != 0u) ? 1u : 0u; break;
    case IR_OR_B:       r[d] = (r[s1] != 0u || r[s2] != 0u) ? 1u : 0u; break;
    case IR_XOR_B:      r[d] = ((r[s1] != 0u) != (r[s2] != 0u)) ? 1u : 0u; break;
    case IR_NOT_B:      r[d] = (r[s1] == 0u) ? 1u : 0u; break;
    default: break;
    }
}

static inline void run_ps4_program(
    thread uint *r,
    uint inst_count,
    uint disable_cycle_accel,
    device const cove_ir_inst_t         *insts,
    device const cove_loop_meta_t       *loop_metas,
    device const cove_param_loop_meta_t *param_loops,
    device const cove_param_step_t      *param_steps)
{
    uint loop_rem[COVE_PS4_MAX_LOOP_DEPTH];
    uint loop_pow[COVE_PS4_MAX_LOOP_DEPTH];
    uint loop_lam[COVE_PS4_MAX_LOOP_DEPTH];
    uint loop_saved_s[COVE_PS4_MAX_LOOP_DEPTH][COVE_PS4_MAX_STATE_REGS];
    uint loop_saved_c[COVE_PS4_MAX_LOOP_DEPTH];
    int lsp = 0;

    uint pc = 0u;
    uint dummy_params[3] = { 0u, 0u, 0u };
    while (pc < inst_count) {
        cove_ir_inst_t ins = insts[pc++];
        if (ins.op == IR_RET) break;
        if (ins.op == IR_JMP) { pc = ins.imm; continue; }
        if (ins.op == IR_JZ) { if (r[ins.src1] == 0u) pc = ins.imm; continue; }
        if (ins.op == IR_LOOP_BEGIN) {
            int d = lsp++;
            loop_rem[d] = ins.imm;
            loop_pow[d] = 1u;
            loop_lam[d] = 0u;
            if (disable_cycle_accel == 0u && ins.dst != 0xFFu) {
                cove_loop_meta_t m = loop_metas[ins.dst];
                for (uint k = 0u; k < m.num_state_regs; k++)
                    loop_saved_s[d][k] = r[m.state_regs[k]];
                if (m.has_counter != 0u) loop_saved_c[d] = r[m.counter_reg];
            }
            continue;
        }
        if (ins.op == IR_LOOP_END) {
            int d = lsp - 1;
            loop_rem[d]--;
            if (loop_rem[d] == 0u) { lsp--; continue; }
            if (disable_cycle_accel == 0u && ins.dst != 0xFFu) {
                cove_loop_meta_t m = loop_metas[ins.dst];
                loop_lam[d]++;
                bool same = true;
                for (uint k = 0u; k < m.num_state_regs; k++) {
                    if (r[m.state_regs[k]] != loop_saved_s[d][k]) { same = false; break; }
                }
                if (same) {
                    uint period = loop_lam[d];
                    uint skip = loop_rem[d] / period;
                    if (m.has_counter != 0u && skip > 0u) {
                        uint delta = r[m.counter_reg] - loop_saved_c[d];
                        r[m.counter_reg] = r[m.counter_reg] + skip * delta;
                    }
                    loop_rem[d] -= skip * period;
                    if (loop_rem[d] == 0u) { lsp--; continue; }
                }
                if (loop_lam[d] == loop_pow[d]) {
                    for (uint k = 0u; k < m.num_state_regs; k++)
                        loop_saved_s[d][k] = r[m.state_regs[k]];
                    if (m.has_counter != 0u) loop_saved_c[d] = r[m.counter_reg];
                    loop_pow[d] <<= 1;
                    loop_lam[d] = 0u;
                }
            }
            pc = ins.imm + 1u;
            continue;
        }
        if (ins.op == IR_PARAM_LOOP) {
            cove_param_loop_meta_t pl = param_loops[ins.dst];
            for (uint st = 0u; st < pl.step_count; st++) {
                cove_param_step_t ps = param_steps[pl.step_offset + st];
                uint pv[3] = { ps.p0, ps.p1, ps.p2 };
                uint tpc = pl.tmpl_pc[ps.tmpl_id];
                uint tlen = pl.tmpl_len[ps.tmpl_id];
                for (uint k = 0u; k < tlen; k++) {
                    exec_ir_op(insts[tpc + k], r, pv);
                }
            }
            continue;
        }
        exec_ir_op(ins, r, dummy_params);
    }
}

template <uint NUM_REGS>
static inline void ps4_eval_shade_impl(
    constant cove_ps4_gpu_uniforms_t    &u,
    device const cove_ir_inst_t         *insts,
    device const cove_loop_meta_t       *loop_metas,
    device const cove_param_loop_meta_t *param_loops,
    device const cove_param_step_t      *param_steps,
    device uchar                        *out_pixels,
    uint2                                gid)
{
    if (gid.x >= u.width || gid.y >= u.height) return;
    uint ss = u.supersample;
    float inv_ss = 1.0f / float(ss);
    float acc_r = 0.0f, acc_g = 0.0f, acc_b = 0.0f;
    uint covered = 0u;

    for (uint sy = 0u; sy < ss; sy++) {
        float py = float(gid.y) + (float(sy) + 0.5f) * inv_ss;
        for (uint sx = 0u; sx < ss; sx++) {
            float px = float(gid.x) + (float(sx) + 0.5f) * inv_ss;
            float du = dd_affine(u.inv_a_hi, u.inv_a_lo, px, u.inv_c_hi, u.inv_c_lo, py, u.inv_e_hi, u.inv_e_lo);
            float dv = dd_affine(u.inv_b_hi, u.inv_b_lo, px, u.inv_d_hi, u.inv_d_lo, py, u.inv_f_hi, u.inv_f_lo);
            if (u.clip_to_domain != 0u &&
                (du < u.shade_dom[0] || du > u.shade_dom[1] || dv < u.shade_dom[2] || dv > u.shade_dom[3])) {
                if (u.use_bg != 0u) {
                    acc_r += float(u.bg_r) / 255.0f;
                    acc_g += float(u.bg_g) / 255.0f;
                    acc_b += float(u.bg_b) / 255.0f;
                    covered++;
                }
                continue;
            }
            uint r[NUM_REGS];
            for (uint i = 0u; i < NUM_REGS; i++) r[i] = 0u;
            r[0] = as_type<uint>(ps_san(clamp(du, u.fn_dom[0], u.fn_dom[1])));
            if (u.m >= 2u) r[1] = as_type<uint>(ps_san(clamp(dv, u.fn_dom[2], u.fn_dom[3])));

            run_ps4_program(r, u.inst_count, u.disable_cycle_accel, insts, loop_metas, param_loops, param_steps);

            float cr = 0.0f, cg = 0.0f, cb = 0.0f;
            if (u.colorspace == 0u && u.n >= 3u) {
                cr = clamp(as_type<float>(r[u.out_regs[0]]), u.fn_rng[0], u.fn_rng[1]);
                cg = clamp(as_type<float>(r[u.out_regs[1]]), u.fn_rng[2], u.fn_rng[3]);
                cb = clamp(as_type<float>(r[u.out_regs[2]]), u.fn_rng[4], u.fn_rng[5]);
            } else if (u.colorspace == 1u) {
                float g = clamp(as_type<float>(r[u.out_regs[0]]), u.fn_rng[0], u.fn_rng[1]);
                cr = cg = cb = g;
            } else if (u.colorspace == 2u && u.n >= 4u) {
                float c = clamp(as_type<float>(r[u.out_regs[0]]), u.fn_rng[0], u.fn_rng[1]);
                float m = clamp(as_type<float>(r[u.out_regs[1]]), u.fn_rng[2], u.fn_rng[3]);
                float y = clamp(as_type<float>(r[u.out_regs[2]]), u.fn_rng[4], u.fn_rng[5]);
                float k = clamp(as_type<float>(r[u.out_regs[3]]), u.fn_rng[6], u.fn_rng[7]);
                cr = (1.0f - c) * (1.0f - k);
                cg = (1.0f - m) * (1.0f - k);
                cb = (1.0f - y) * (1.0f - k);
            }
            acc_r += clamp(cr, 0.0f, 1.0f);
            acc_g += clamp(cg, 0.0f, 1.0f);
            acc_b += clamp(cb, 0.0f, 1.0f);
            covered++;
        }
    }
    if (covered == 0u) return;
    float norm = 1.0f / float(covered);
    uint off = gid.y * u.stride_bytes + gid.x * u.pix_format;
    out_pixels[off + 0u] = uchar(clamp(acc_r * norm * 255.0f + 0.5f, 0.0f, 255.0f));
    out_pixels[off + 1u] = uchar(clamp(acc_g * norm * 255.0f + 0.5f, 0.0f, 255.0f));
    out_pixels[off + 2u] = uchar(clamp(acc_b * norm * 255.0f + 0.5f, 0.0f, 255.0f));
    if (u.pix_format == 4u) out_pixels[off + 3u] = 255u;
}

kernel void ps4_eval_shade_fast16(
    constant cove_ps4_gpu_uniforms_t    &u           [[buffer(0)]],
    device const cove_ir_inst_t         *insts       [[buffer(1)]],
    device const cove_loop_meta_t       *loop_metas  [[buffer(2)]],
    device const cove_param_loop_meta_t *param_loops [[buffer(3)]],
    device const cove_param_step_t      *param_steps [[buffer(4)]],
    device uchar                        *out_pixels  [[buffer(5)]],
    uint2                                gid         [[thread_position_in_grid]])
{
    ps4_eval_shade_impl<COVE_PS4_FAST_REGS>(u, insts, loop_metas, param_loops, param_steps, out_pixels, gid);
}

kernel void ps4_eval_shade_full64(
    constant cove_ps4_gpu_uniforms_t    &u           [[buffer(0)]],
    device const cove_ir_inst_t         *insts       [[buffer(1)]],
    device const cove_loop_meta_t       *loop_metas  [[buffer(2)]],
    device const cove_param_loop_meta_t *param_loops [[buffer(3)]],
    device const cove_param_step_t      *param_steps [[buffer(4)]],
    device uchar                        *out_pixels  [[buffer(5)]],
    uint2                                gid         [[thread_position_in_grid]])
{
    ps4_eval_shade_impl<COVE_PS4_MAX_REGS>(u, insts, loop_metas, param_loops, param_steps, out_pixels, gid);
}

kernel void ps4_eval_points_full64(
    constant cove_ps4_gpu_uniforms_t    &u           [[buffer(0)]],
    device const cove_ir_inst_t         *insts       [[buffer(1)]],
    device const cove_loop_meta_t       *loop_metas  [[buffer(2)]],
    device const cove_param_loop_meta_t *param_loops [[buffer(3)]],
    device const cove_param_step_t      *param_steps [[buffer(4)]],
    device const float                  *inputs      [[buffer(5)]],
    device float                        *outputs     [[buffer(6)]],
    uint                                 gid         [[thread_position_in_grid]])
{
    if (gid >= u.width) return;
    uint r[COVE_PS4_MAX_REGS];
    for (uint i = 0u; i < COVE_PS4_MAX_REGS; i++) r[i] = 0u;
    for (uint i = 0u; i < u.m; i++) {
        float x = clamp(inputs[gid * u.m + i], u.fn_dom[2u * i], u.fn_dom[2u * i + 1u]);
        r[i] = as_type<uint>(ps_san(x));
    }
    run_ps4_program(r, u.inst_count, u.disable_cycle_accel, insts, loop_metas, param_loops, param_steps);
    for (uint i = 0u; i < u.n; i++) {
        outputs[gid * u.n + i] = clamp(as_type<float>(r[u.out_regs[i]]), u.fn_rng[2u * i], u.fn_rng[2u * i + 1u]);
    }
}

/* ============================================================================
 * Engine 2A: How Much of Each Pixel a Crowded Path Covers
 * ============================================================================ */

struct seg_in_t {
    float x0, y0;
    float x1, y1;
};

/* The part of an edge in one row of tiles: where it begins and ends, and the tiles it goes through (none if it stays
 * left of the page; from `tx1 + 1` on they are to its right). */
struct in_row_t {
    float y0, y1;    /* from the top of the row */
    float xa;        /* at y0 */
    int   tx0, tx1;
};

static inline bool in_tile_row(const cove_gpu_edge_t e, int ty, int height, int tiles_x, thread in_row_t &r) {
    float top = float(ty * 8);
    float y0 = max(e.y0, top), y1 = min(e.y1, float(min(ty * 8 + 8, height)));
    if (y0 >= y1) return false;
    float xb = (y1 == e.y1) ? e.x1 : e.x0 + (y1 - e.y0) * e.dx_dy;
    r.xa = e.x0 + (y0 - e.y0) * e.dx_dy;
    r.y0 = y0 - top;
    r.y1 = y1 - top;
    r.tx0 = max(0, int(floor(min(r.xa, xb) * (1.0f / 16.0f))));
    r.tx1 = clamp(int(floor(max(r.xa, xb) * (1.0f / 16.0f))), -1, tiles_x - 1);
    return true;
}

/* The first sub-row whose middle is at or below `y`. */
static inline int first_subrow(float y, float S) {
    int k = max(0, int(ceil(y * S - 0.5f)));
    if ((float(k) + 0.5f) / S < y) k++;
    if (k > 0 && (float(k) - 0.5f) / S >= y) k--;
    return k;
}

/* The backdrop area is counted in these parts of a pixel. */
constant float AREA_UNIT = 1048576.0f;

/* Pass 0: Orient edges (y0 < y1), compute dx_dy, clear horizontal/out-of-bounds edges. */
kernel void hairlines_prep_edges(
    constant cove_hairline_gpu_uniforms_t &u      [[buffer(0)]],
    device const seg_in_t                 *segs   [[buffer(1)]],
    device cove_gpu_edge_t                *edges  [[buffer(2)]],
    uint                                   gid    [[thread_position_in_grid]])
{
    if (gid >= u.seg_count) return;
    seg_in_t s = segs[gid];
    cove_gpu_edge_t e;
    if (s.y0 == s.y1) {
        e.x0 = e.y0 = e.x1 = e.y1 = e.dx_dy = 0.0f;
        e.dir = 0;
        edges[gid] = e;
        return;
    }
    if (s.y0 < s.y1) {
        e.x0 = s.x0; e.y0 = s.y0; e.x1 = s.x1; e.y1 = s.y1; e.dir = 1;
    } else {
        e.x0 = s.x1; e.y0 = s.y1; e.x1 = s.x0; e.y1 = s.y0; e.dir = -1;
    }
    if (e.y1 <= 0.0f || e.y0 >= float(u.height)) {
        e.dir = 0;
        edges[gid] = e;
        return;
    }
    e.dx_dy = (e.x1 - e.x0) / (e.y1 - e.y0);
    edges[gid] = e;
}

/* Pass 1: counts the edges in each tile, and notes for the tiles to the right of an edge in the same row that it is
 * there: the change of the winding in each sub-row, and that of its mean in each row of pixels. */
kernel void hairlines_tile_count(
    constant cove_hairline_gpu_uniforms_t &u             [[buffer(0)]],
    device const cove_gpu_edge_t          *edges         [[buffer(1)]],
    device atomic_uint                    *tile_counts   [[buffer(2)]],
    device atomic_int                     *backdrop_diff [[buffer(3)]],
    device atomic_int                     *area_diff     [[buffer(4)]],
    uint                                   gid           [[thread_position_in_grid]])
{
    if (gid >= u.seg_count) return;
    cove_gpu_edge_t e = edges[gid];
    if (e.dir == 0) return;

    int S = int(u.subrows), height = int(u.height), tiles_x = int(u.tiles_x);
    int ty0 = max(0, int(e.y0) >> 3), ty1 = min((height - 1) >> 3, int(e.y1) >> 3);
    for (int ty = ty0; ty <= ty1; ty++) {
        in_row_t r;
        if (!in_tile_row(e, ty, height, tiles_x, r)) continue;
        for (int tx = r.tx0; tx <= r.tx1; tx++)
            atomic_fetch_add_explicit(&tile_counts[ty * tiles_x + tx], 1u, memory_order_relaxed);
        int col = r.tx1 + 1;
        if (col >= tiles_x) continue;

        int k0 = first_subrow(r.y0, float(S)), k1 = first_subrow(r.y1, float(S));
        if (k0 < k1) {
            device atomic_int *diff = backdrop_diff + col * (height * S + 1) + ty * 8 * S;
            atomic_fetch_add_explicit(&diff[k0], e.dir, memory_order_relaxed);
            atomic_fetch_add_explicit(&diff[k1], -e.dir, memory_order_relaxed);
        }
        device atomic_int *diff = area_diff + col * (height + 2) + ty * 8;
        int before = 0;
        for (int row = int(r.y0); float(row) < r.y1; row++) {
            int own = e.dir * int((min(r.y1, float(row + 1)) - max(r.y0, float(row))) * AREA_UNIT);
            if (own != before) atomic_fetch_add_explicit(&diff[row], own - before, memory_order_relaxed);
            before = own;
        }
        atomic_fetch_add_explicit(&diff[int(ceil(r.y1))], -before, memory_order_relaxed);
    }
}

/* Pass 1B: sums both backdrops down each tile column (1 thread per column). */
kernel void hairlines_backdrop_vprefix(
    constant cove_hairline_gpu_uniforms_t &u        [[buffer(0)]],
    device int                            *backdrop [[buffer(1)]],
    device int                            *area     [[buffer(2)]],
    uint                                   col      [[thread_position_in_grid]])
{
    uint total = u.height * u.subrows;
    int acc = 0;
    for (uint sr = 0u; sr < total; sr++) acc = backdrop[col * (total + 1u) + sr] += acc;
    acc = 0;
    for (uint row = 0u; row < u.height; row++) acc = area[col * (u.height + 2u) + row] += acc;
}

/* Pass 1C: sums them from left to right (1 thread per sub-row, then per row). */
kernel void hairlines_backdrop_hprefix(
    constant cove_hairline_gpu_uniforms_t &u        [[buffer(0)]],
    device int                            *backdrop [[buffer(1)]],
    device int                            *area     [[buffer(2)]],
    uint                                   at       [[thread_position_in_grid]])
{
    uint total = u.height * u.subrows;
    int acc = 0;
    if (at < total)
        for (uint col = 0u; col < u.tiles_x; col++) acc = backdrop[col * (total + 1u) + at] += acc;
    else
        for (uint col = 0u; col < u.tiles_x; col++) acc = area[col * (u.height + 2u) + at - total] += acc;
}

/* Pass 2: puts the edges into their tiles. */
kernel void hairlines_tile_scatter(
    constant cove_hairline_gpu_uniforms_t &u            [[buffer(0)]],
    device const cove_gpu_edge_t          *edges        [[buffer(1)]],
    device atomic_uint                    *tile_cursors [[buffer(2)]],
    device cove_tile_edge_t               *bin_edges    [[buffer(3)]],
    device atomic_uint                    *overflow     [[buffer(4)]],
    uint                                   gid          [[thread_position_in_grid]])
{
    if (gid >= u.seg_count) return;
    cove_gpu_edge_t e = edges[gid];
    if (e.dir == 0) return;

    int height = int(u.height), tiles_x = int(u.tiles_x);
    int ty0 = max(0, int(e.y0) >> 3), ty1 = min((height - 1) >> 3, int(e.y1) >> 3);
    for (int ty = ty0; ty <= ty1; ty++) {
        in_row_t r;
        if (!in_tile_row(e, ty, height, tiles_x, r)) continue;
        cove_tile_edge_t te;
        te.y0 = r.y0;
        te.y1 = e.dir > 0 ? r.y1 : -r.y1;
        te.dx_dy = e.dx_dy;
        for (int tx = r.tx0; tx <= r.tx1; tx++) {
            te.x = r.xa - float(tx * 16);
            uint pos = atomic_fetch_add_explicit(&tile_cursors[ty * tiles_x + tx], 1u, memory_order_relaxed);
            if (pos < u.max_bin_entries) bin_edges[pos] = te;
            else atomic_store_explicit(overflow, 1u, memory_order_relaxed);
        }
    }
}

/* Stratified Latin-hypercube phase in (0, 1) across S=8 or S=16 sub-rows:
 * yields 16 * 224 = 3,584 distinct stratified horizontal coordinates per pixel
 * (0.00028 px effective spacing) and prevents periodic Moire resonance! */
static inline float subrow_stratified_phi(uint s, uint S) {
    if (S == 16u) return (float(((s * 9u + 5u) & 15u)) + 0.5f) * (1.0f / 16.0f);
    return (float(((s * 5u + 3u) & 7u)) + 0.5f) * (1.0f / 8.0f);
}

/* The exact area to the right of an edge in one row of 16 pixels, as differences from pixel to pixel. The edge goes from
 * `xa` to `xb`, in pixels, while the row passes by `h` of its height (less than 0 for an edge that goes up).
 * In whole numbers, whose sum is the same in any order. */
static inline void add_area(thread uint *sums, float xa, float xb, float h) {
    float l = min(xa, xb), r = max(xa, xb);
    if (l >= 16.0f) return;
    if (r <= 0.0f) { sums[0] += int(rint(h * AREA_UNIT)); return; }
    float per = h / max(r - l, 1e-20f);
    if (l < 0.0f) { sums[0] += int(rint(per * -l * AREA_UNIT)); h -= per * -l; l = 0.0f; }
    if (r > 16.0f) { h = per * (16.0f - l); r = 16.0f; }
    int first = min(int(l), 15);
    if (r <= float(first + 1)) {
        float mean = 0.5f * (l + r) - float(first);
        sums[first] += int(rint(h * (1.0f - mean) * AREA_UNIT));
        sums[first + 1] += int(rint(h * mean * AREA_UNIT));
        return;
    }
    /* Of every pixel it crosses, the part covered by the time it leaves. */
    float before = 0.0f, passed = 0.0f;
    for (int p = first; p < 16 && float(p) < r; p++) {
        float a = max(l, float(p)), b = min(r, float(p + 1));
        float inside = per * (b - a);
        float covered = passed + inside * (float(p + 1) - 0.5f * (a + b));
        sums[p] += int(rint((covered - before) * AREA_UNIT));
        before = covered;
        passed += inside;
    }
    int last = min(int(ceil(r)), 16);
    sums[last] += int(rint((h - before) * AREA_UNIT));
}

/* Pass 3: samples a row of 16 pixels (one threadgroup) at 224 places per pixel along each sub-row, 4 sub-rows at once,
 * without sorting, and adds up the exact area beside every edge. */
kernel void hairlines_raster_tile(
    constant cove_hairline_gpu_uniforms_t &u            [[buffer(0)]],
    device const cove_tile_edge_t         *bin_edges    [[buffer(1)]],
    device const uint                     *tile_offsets [[buffer(2)]],
    device const int                      *backdrop     [[buffer(3)]],
    device float4                         *coverage     [[buffer(4)]],
    device const int                      *backdrop_area [[buffer(5)]],
    uint2                                  tgp          [[threadgroup_position_in_grid]],
    uint                                   tid          [[thread_index_in_threadgroup]])
{
    uint tx = tgp.x;
    uint py = tgp.y;
    if (tx >= u.tiles_x || py >= u.height) return;

    uint ty = py >> 3;
    uint ry = py & 7u;
    uint tile_idx = ty * u.tiles_x + tx;
    uint e_start = tile_offsets[tile_idx];
    uint e_end   = tile_offsets[tile_idx + 1u];
    if (e_end > u.max_bin_entries) return;
    uint e_cnt   = e_end - e_start;

    /* 2x16-bit biased winding deltas (bias 0x8000 per half -> +/-32767 net delta per 1/224-px bin):
     * w_pack[0] holds sub-rows (0, 1); w_pack[1] holds sub-rows (2, 3). Total: 28,672 B. */
    threadgroup atomic_uint w_pack[2][3584];
    threadgroup int         sg_totals[4][8];
    threadgroup int         sg_offsets[4][8];
    threadgroup float       cov_accum[16];
    threadgroup float       winding_accum[16];
    threadgroup float       bare_accum[16];
    threadgroup uint        area_sums[17][8];

    if (tid < 16u) { cov_accum[tid] = 0.0f; winding_accum[tid] = 0.0f; bare_accum[tid] = 0.0f; }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    uint S = u.subrows;
    float inv_S = 1.0f / float(S);
    uint bcol = tx * (u.height * S + 1u) + py * S;
    uint area = 0u;

    {
        uint sg_id = tid >> 5;
        uint sg_lane = tid & 31u;
        uint bin_base = tid * 14u;

        if (e_cnt == 0u) {
            if (tid < 16u) {
                float acc = 0.0f;
                for (uint s = 0u; s < S; s++) {
                    int w_back = backdrop[bcol + s];
                    bool filled = (u.fill_rule == 0u) ? (w_back != 0) : ((w_back & 1) != 0);
                    if (filled) acc += 1.0f;
                }
                cov_accum[tid] = acc;
            }
        } else {
            uint sums[17];
            for (uint p = 0u; p < 17u; p++) sums[p] = 0u;
            for (uint i = tid; i < e_cnt; i += 256u) {
                cove_tile_edge_t te = bin_edges[e_start + i];
                float ya = max(te.y0, float(ry)), yb = min(fabs(te.y1), float(ry + 1u));
                if (ya >= yb) continue;
                float xa = te.x + (ya - te.y0) * te.dx_dy, xb = te.x + (yb - te.y0) * te.dx_dy;
                add_area(sums, xa, xb, te.y1 > 0.0f ? yb - ya : ya - yb);
            }
            for (uint p = 0u; p < 17u; p++) {
                uint sum = simd_sum(sums[p]);
                if (sg_lane == 0u) area_sums[p][sg_id] = sum;
            }
            threadgroup_barrier(mem_flags::mem_threadgroup);
            if (tid < 16u) {
                for (uint p = 0u; p <= tid; p++) for (uint g = 0u; g < 8u; g++) area += area_sums[p][g];
                area += uint(backdrop_area[tx * (u.height + 2u) + py]);
            }

            for (uint s_base = 0u; s_base < S; s_base += 4u) {
                if (s_base > 0u) threadgroup_barrier(mem_flags::mem_threadgroup);

                float4 ys = float(ry) + (float(s_base) + float4(0.5f, 1.5f, 2.5f, 3.5f)) * inv_S;
                float phi0 = subrow_stratified_phi(s_base + 0u, S);
                float phi1 = subrow_stratified_phi(s_base + 1u, S);
                float phi2 = subrow_stratified_phi(s_base + 2u, S);
                float phi3 = subrow_stratified_phi(s_base + 3u, S);

                /* Initialize 2 x 3584 packed bins to 0x80008000u (28 stores/thread) */
                for (uint k = 0u; k < 14u; k++) {
                    atomic_store_explicit(&w_pack[0][bin_base + k], 0x80008000u, memory_order_relaxed);
                    atomic_store_explicit(&w_pack[1][bin_base + k], 0x80008000u, memory_order_relaxed);
                }
                threadgroup_barrier(mem_flags::mem_threadgroup);

                /* One pass over the edges updates all 4 sub-rows. What passes left of the tile counts from its first
                 * place on. */
                float4 phis = float4(phi0, phi1, phi2, phi3);
                for (uint i = tid; i < e_cnt; i += 256u) {
                    cove_tile_edge_t te = bin_edges[e_start + i];
                    float end = fabs(te.y1);
                    if (te.y0 > ys.w || end <= ys.x) continue;
                    uint d_lo = te.y1 > 0.0f ? 1u : 0xFFFFFFFFu;
                    uint d_hi = te.y1 > 0.0f ? 0x00010000u : 0xFFFF0000u;
                    float4 x = (te.x + (ys - te.y0) * te.dx_dy) * 224.0f;
                    int4 b = int4(ceil(clamp(x - phis, 0.0f, 3584.0f)));
                    bool4 on = ys >= te.y0 && ys < end && b < 3584;
                    if (on.x) atomic_fetch_add_explicit(&w_pack[0][b.x], d_lo, memory_order_relaxed);
                    if (on.y) atomic_fetch_add_explicit(&w_pack[0][b.y], d_hi, memory_order_relaxed);
                    if (on.z) atomic_fetch_add_explicit(&w_pack[1][b.z], d_lo, memory_order_relaxed);
                    if (on.w) atomic_fetch_add_explicit(&w_pack[1][b.w], d_hi, memory_order_relaxed);
                }
                threadgroup_barrier(mem_flags::mem_threadgroup);

                /* Fused hardware SIMD 2-level prefix sum over ALL 4 sub-rows in ONE barrier pair! */
                int c0 = 0, c1 = 0, c2 = 0, c3 = 0;
                for (uint k = 0u; k < 14u; k++) {
                    uint v01 = atomic_load_explicit(&w_pack[0][bin_base + k], memory_order_relaxed);
                    uint v23 = atomic_load_explicit(&w_pack[1][bin_base + k], memory_order_relaxed);
                    c0 += int(v01 & 0xFFFFu) - 0x8000;
                    c1 += int(v01 >> 16) - 0x8000;
                    c2 += int(v23 & 0xFFFFu) - 0x8000;
                    c3 += int(v23 >> 16) - 0x8000;
                }
                int p0 = simd_prefix_exclusive_sum(c0);
                int p1 = simd_prefix_exclusive_sum(c1);
                int p2 = simd_prefix_exclusive_sum(c2);
                int p3 = simd_prefix_exclusive_sum(c3);
                if (sg_lane == 31u) {
                    sg_totals[0][sg_id] = p0 + c0;
                    sg_totals[1][sg_id] = p1 + c1;
                    sg_totals[2][sg_id] = p2 + c2;
                    sg_totals[3][sg_id] = p3 + c3;
                }
                threadgroup_barrier(mem_flags::mem_threadgroup);

                if (tid < 4u) {
                    int acc = 0;
                    for (uint j = 0u; j < 8u; j++) {
                        sg_offsets[tid][j] = acc;
                        acc += sg_totals[tid][j];
                    }
                }
                threadgroup_barrier(mem_flags::mem_threadgroup);

                int w0 = backdrop[bcol + s_base + 0u] + sg_offsets[0][sg_id] + p0;
                int w1 = backdrop[bcol + s_base + 1u] + sg_offsets[1][sg_id] + p1;
                int w2 = backdrop[bcol + s_base + 2u] + sg_offsets[2][sg_id] + p2;
                int w3 = backdrop[bcol + s_base + 3u] + sg_offsets[3][sg_id] + p3;
                uint hits = 0u;
                int winding = 0, bare = 0;
                if (u.fill_rule == 0u) {
                    for (uint k = 0u; k < 14u; k++) {
                        uint v01 = atomic_load_explicit(&w_pack[0][bin_base + k], memory_order_relaxed);
                        uint v23 = atomic_load_explicit(&w_pack[1][bin_base + k], memory_order_relaxed);
                        w0 += int(v01 & 0xFFFFu) - 0x8000;
                        w1 += int(v01 >> 16) - 0x8000;
                        w2 += int(v23 & 0xFFFFu) - 0x8000;
                        w3 += int(v23 >> 16) - 0x8000;
                        int4 w = int4(w0, w1, w2, w3);
                        winding += w0 + w1 + w2 + w3;
                        hits += popcount(uint(w0 != 0) | uint(w1 != 0) << 1 | uint(w2 != 0) << 2 | uint(w3 != 0) << 3);
                        int4 one = select(int4(0), int4(1), abs(w) == 1);
                        bare += one.x + one.y + one.z + one.w;
                    }
                } else {
                    for (uint k = 0u; k < 14u; k++) {
                        uint v01 = atomic_load_explicit(&w_pack[0][bin_base + k], memory_order_relaxed);
                        uint v23 = atomic_load_explicit(&w_pack[1][bin_base + k], memory_order_relaxed);
                        w0 += int(v01 & 0xFFFFu) - 0x8000;
                        w1 += int(v01 >> 16) - 0x8000;
                        w2 += int(v23 & 0xFFFFu) - 0x8000;
                        w3 += int(v23 >> 16) - 0x8000;
                        int4 w = abs(int4(w0, w1, w2, w3));
                        winding += w0 + w1 + w2 + w3;
                        hits += uint(w0 & 1) + uint(w1 & 1) + uint(w2 & 1) + uint(w3 & 1);
                        int4 more = select(-w, w, (w & 1) != 0);
                        bare += more.x + more.y + more.z + more.w;
                    }
                }
                /* Reduce hits across the 16 threads of each pixel (lx = tid >> 4) in 4 SIMD shuffles! */
                hits += simd_shuffle_xor(hits, 8u);
                hits += simd_shuffle_xor(hits, 4u);
                hits += simd_shuffle_xor(hits, 2u);
                hits += simd_shuffle_xor(hits, 1u);
                winding += simd_shuffle_xor(winding, 8u);
                winding += simd_shuffle_xor(winding, 4u);
                winding += simd_shuffle_xor(winding, 2u);
                winding += simd_shuffle_xor(winding, 1u);
                bare += simd_shuffle_xor(bare, 8u);
                bare += simd_shuffle_xor(bare, 4u);
                bare += simd_shuffle_xor(bare, 2u);
                bare += simd_shuffle_xor(bare, 1u);
                if ((tid & 15u) == 0u) {
                    cov_accum[tid >> 4] += float(hits) * (1.0f / 224.0f);
                    winding_accum[tid >> 4] += float(winding) * (1.0f / 224.0f);
                    bare_accum[tid >> 4] += float(bare) * (1.0f / 224.0f);
                }
            }
        }
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }

    uint px = tx * 16u + tid;
    if (tid < 16u && px < u.width) {
        float share = cov_accum[tid] * inv_S;
        coverage[py * u.width + px] = (e_cnt == 0u) ? float4(share) :
            float4(share, bare_accum[tid] * inv_S, fabs(winding_accum[tid]) * inv_S, fabs(float(as_type<int>(area)) / AREA_UNIT));
    }
}

/* ============================================================================
 * Engine 3: Which Triangle of a Lattice Mesh Is on Top (ISO 32000 8.7.4.5.6)
 * ============================================================================ */

/* A big-endian number of 1 to 4 bytes. */
static inline float whole_number(device const uchar *at, uint bytes) {
    uint v = at[0];
    for (uint i = 1u; i < bytes; i++) v = v << 8 | at[i];
    return float(v);
}

/* Leaves in every pixel the number, from 1, of the last triangle over its centre. Corners are first rounded to
 * 1/256 of a pixel: what triangles share is then the same for both, and no centre between them is missed. */
kernel void lattice_top(
    constant cove_lattice_uniforms_t &u [[buffer(0)]],
    device const uchar *data [[buffer(1)]],
    device atomic_uint *top [[buffer(2)]],
    device uint *too_large [[buffer(3)]],
    uint2 gid [[thread_position_in_grid]])
{
    /* From the last row, as what comes later hides what is before it. */
    const uint cell = (u.rows - 2u - gid.y) * u.per_row + gid.x;
    int2 p[4];
    for (uint i = 0u; i < 4u; i++) {
        device const uchar *at = data + (ulong)(cell + (i & 1u) + (i >> 1) * u.per_row) * u.stride;
        const float x = whole_number(at, u.coordinate_bytes), y = whole_number(at + u.coordinate_bytes, u.coordinate_bytes);
        p[i] = int2(rint(float2(u.x[0] * x + u.x[1] * y + u.x[2], u.y[0] * x + u.y[1] * y + u.y[2])));
    }
    const int2 low = min(min(p[0], p[1]), min(p[2], p[3])), high = max(max(p[0], p[1]), max(p[2], p[3]));
    /* The products below must fit. */
    if (any(high - low > 64 * 256)) { *too_large = 1u; return; }
    /* Pixels whose centres are not outside: (n * 256 + 128). */
    const int2 from = max((low + 127) >> 8, 0), to = min((high - 128) >> 8, int2(u.width, u.height) - 1);
    for (int y = from.y; y <= to.y; y++) {
        for (int x = from.x; x <= to.x; x++) {
            device atomic_uint *here = top + (uint)y * u.width + (uint)x;
            const uint number = 2u * cell + 1u;
            if (atomic_load_explicit(here, memory_order_relaxed) > number) continue;
            const int2 c = int2(x, y) * 256 + 128;
            for (uint half_ = 0u; half_ < 2u; half_++) {
                const int2 a = p[half_], b = p[half_ + 1u], d = p[half_ + 2u];
                const int e0 = (d.x - b.x) * (c.y - b.y) - (d.y - b.y) * (c.x - b.x);
                const int e1 = (a.x - d.x) * (c.y - d.y) - (a.y - d.y) * (c.x - d.x);
                const int e2 = (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
                const bool inside = (e0 >= 0 && e1 >= 0 && e2 >= 0) || (e0 <= 0 && e1 <= 0 && e2 <= 0);
                if (inside && (e0 | e1 | e2) != 0) atomic_fetch_max_explicit(here, number + half_, memory_order_relaxed);
            }
        }
    }
}

/* ============================================================================
 * Utility: Single-Threadgroup Exclusive Prefix Sum (N up to 262,144 tiles)
 * Keeps entire Count -> Scan -> Scatter -> Raster inside ONE MTLCommandBuffer!
 * ============================================================================ */

kernel void tile_prefix_sum(
    constant uint      &count        [[buffer(0)]],
    device const uint  *tile_counts  [[buffer(1)]],
    device uint        *tile_offsets [[buffer(2)]],
    device uint        *tile_cursors [[buffer(3)]],
    uint                tid          [[thread_index_in_threadgroup]])
{
    threadgroup uint block_sums[256];
    uint chunk = (count + 255u) / 256u;
    uint start = tid * chunk;
    uint end   = min(start + chunk, count);

    uint local_sum = 0u;
    for (uint i = start; i < end; i++) {
        local_sum += tile_counts[i];
    }
    block_sums[tid] = local_sum;
    threadgroup_barrier(mem_flags::mem_threadgroup);

    /* Exclusive scan over 256 block sums (Blelloch / serial-safe in threadgroup) */
    if (tid == 0u) {
        uint acc = 0u;
        for (uint b = 0u; b < 256u; b++) {
            uint v = block_sums[b];
            block_sums[b] = acc;
            acc += v;
        }
        tile_offsets[count] = acc;
    }
    threadgroup_barrier(mem_flags::mem_threadgroup);

    uint base = block_sums[tid];
    for (uint i = start; i < end; i++) {
        uint c = tile_counts[i];
        tile_offsets[i] = base;
        tile_cursors[i] = base;
        base += c;
    }
}

