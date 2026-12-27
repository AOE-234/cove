/* Which parts of a table loop can be computed with small exact numbers.
 *
 * Integers below 2^24 are exact in a float, and a remainder by a constant is
 * then one rounded product and one fused multiply-add. If all that a round
 * keeps is a remainder, it may as well be the one closest to zero, which leaves
 * even more room; the usual one is restored at the end. Where only the lowest
 * 16 bits decide, 16-bit integers do. Both are much quicker on the graphics
 * processor than 32-bit integers, and give the same bits.
 *
 * Everything here is proven from the program and the numbers in its table, for
 * registers that begin within `most`; the shader checks that they do. */

#include "cove_metal_ps4_internal.h"

#include <stdlib.h>
#include <string.h>

#define EXACT_FLOAT (1 << 24)
#define REGS 8

typedef struct { int64_t lo, hi; } range_t;

typedef struct {
    range_t reg[COVE_PS4_MAX_REGS];
    range_t param[4];
    int wraps;            /* something left the 32 bits */
} ranges_t;

static const range_t FULL = { INT32_MIN, INT32_MAX };

static int64_t least(int64_t a, int64_t b) { return a < b ? a : b; }
static int64_t most_of(int64_t a, int64_t b) { return a > b ? a : b; }

static range_t within(ranges_t *s, int64_t lo, int64_t hi) {
    if (lo < INT32_MIN || hi > INT32_MAX) {
        s->wraps = 1;
        return FULL;
    }
    return (range_t){ lo, hi };
}

static range_t product(ranges_t *s, range_t a, range_t b) {
    int64_t p = a.lo * b.lo, q = a.lo * b.hi, r = a.hi * b.lo, t = a.hi * b.hi;
    return within(s, least(least(p, q), least(r, t)), most_of(most_of(p, q), most_of(r, t)));
}

/* All values with the bits up to the highest one of either. */
static range_t bits_of(range_t a, range_t b) {
    int64_t all = a.hi | b.hi;
    if (a.lo < 0 || b.lo < 0) return FULL;
    while (all & (all + 1)) all |= all >> 1;
    return (range_t){ 0, all };
}

static range_t masked(range_t a, range_t b) {
    if (a.lo >= 0 && b.lo >= 0) return (range_t){ 0, least(a.hi, b.hi) };
    if (a.lo >= 0) return (range_t){ 0, a.hi };
    if (b.lo >= 0) return (range_t){ 0, b.hi };
    return FULL;
}

/* The range after one instruction. A remainder keeps the sign, or is the one
 * closest to zero if `centered`. */
static int step(ranges_t *s, const cove_ir_inst_t *ins, int64_t centered) {
    range_t a = s->reg[ins->src1 % COVE_PS4_MAX_REGS], b = s->reg[ins->src2 % COVE_PS4_MAX_REGS], out;
    range_t imm = { (int32_t)ins->imm, (int32_t)ins->imm };
    switch (ins->op) {
    case IR_NOP: return 1;
    case IR_MOV: out = a; break;
    case IR_LOAD_IMM: out = imm; break;
    case IR_LOAD_PARAM: out = s->param[ins->src1 & 3]; break;
    case IR_ADD_I: out = within(s, a.lo + b.lo, a.hi + b.hi); break;
    case IR_ADD_I_IMM: out = within(s, a.lo + imm.lo, a.hi + imm.hi); break;
    case IR_SUB_I: out = within(s, a.lo - b.hi, a.hi - b.lo); break;
    case IR_NEG_I: out = within(s, -a.hi, -a.lo); break;
    case IR_MUL_I: out = product(s, a, b); break;
    case IR_MUL_I_IMM: out = product(s, a, imm); break;
    case IR_AND_I: out = masked(a, b); break;
    case IR_AND_I_IMM: out = masked(a, imm); break;
    case IR_OR_I: case IR_XOR_I: out = bits_of(a, b); break;
    case IR_NOT_I: out = (range_t){ -1 - a.hi, -1 - a.lo }; break;
    case IR_MOD_I_IMM:
        if (imm.lo <= 1) return 0;
        if (centered) out = (range_t){ -centered, centered };
        else out = (range_t){ a.lo < 0 ? 1 - imm.lo : 0, a.lo < 0 ? imm.lo - 1 : least(a.hi, imm.lo - 1) };
        break;
    default: return 0;
    }
    s->reg[ins->dst % COVE_PS4_MAX_REGS] = out;
    return 1;
}

typedef struct {
    const cove_ir_inst_t *insts;
    uint32_t len;
    range_t param[4];
    int64_t modulus;      /* 0: 16-bit integers */
    int16_t next[1 << REGS]; /* what holds remainders after it, for each case before it: -1 not known yet, -2 impossible */
} template_t;

static void begin(ranges_t *s, const template_t *t, uint32_t live, const int64_t *lo, const int64_t *hi) {
    for (int r = 0; r < COVE_PS4_MAX_REGS; r++)
        s->reg[r] = r < REGS && (live >> r & 1) ? (range_t){ lo[r], hi[r] } : FULL;
    memcpy(s->param, t->param, sizeof s->param);
    s->wraps = 0;
}

static int only_low_bits(const template_t *t, uint32_t live, const int64_t *zero, const int64_t *most) {
    ranges_t s;
    begin(&s, t, live, zero, most);
    for (uint32_t k = 0; k < t->len; k++) {
        const cove_ir_inst_t *ins = &t->insts[k];
        if (ins->op == IR_MOD_I_IMM) {
            range_t a = s.reg[ins->src1 % COVE_PS4_MAX_REGS];
            if (ins->imm > 1 << 16 || (ins->imm & (ins->imm - 1)) || a.lo < 0) return 0;
        }
        if (!step(&s, ins, 0)) return 0;
    }
    return 1;
}

static int only_remainders(const template_t *t, uint32_t live, const int64_t *zero, const int64_t *most, int64_t *modulus) {
    ranges_t s;
    int64_t d = 0, lo[REGS], hi[REGS], centre;
    begin(&s, t, live, zero, most);
    for (uint32_t k = 0; k < t->len; k++) {
        const cove_ir_inst_t *ins = &t->insts[k];
        switch (ins->op) {
        case IR_MOD_I_IMM:
            if (d && d != (int32_t)ins->imm) return 0;
            d = (int32_t)ins->imm;
            if (d < 8 || d > EXACT_FLOAT / 2 || s.reg[ins->src1 % COVE_PS4_MAX_REGS].lo < 0) return 0;
            break;
        case IR_AND_I: case IR_AND_I_IMM: case IR_OR_I: case IR_XOR_I: case IR_NOT_I:
            return 0;
        }
        if (!step(&s, ins, 0) || s.wraps) return 0;
    }
    if (!d) return 0;
    /* The quotient is off by less than 2/d, so a remainder is at most 2 beyond the half. */
    centre = d / 2 + 3;
    for (int r = 0; r < REGS; r++) {
        lo[r] = -centre;
        hi[r] = most_of(most[r], centre);
    }
    begin(&s, t, live, lo, hi);
    for (uint32_t k = 0; k < t->len; k++) {
        const cove_ir_inst_t *ins = &t->insts[k];
        range_t out;
        if (!step(&s, ins, centre)) return 0;
        out = s.reg[ins->dst % COVE_PS4_MAX_REGS];
        if (ins->op != IR_NOP && (out.lo < -EXACT_FLOAT || out.hi > EXACT_FLOAT)) return 0;
    }
    *modulus = d;
    return 1;
}

/* Which registers hold a remainder after a round, if `before` did. The others
 * hold their true value; anything in between is not to be kept. */
static int remainders_after(template_t *t, uint32_t live, uint32_t before) {
    enum { TRUE_VALUE, REMAINDER, MIXED };
    uint8_t kind[COVE_PS4_MAX_REGS] = { 0 };
    int after = 0;
    if (t->next[before] != -1) return t->next[before];
    for (int r = 0; r < REGS; r++) kind[r] = before >> r & 1 ? REMAINDER : TRUE_VALUE;
    for (uint32_t k = 0; k < t->len; k++) {
        const cove_ir_inst_t *ins = &t->insts[k];
        uint8_t a = kind[ins->src1 % COVE_PS4_MAX_REGS], b = kind[ins->src2 % COVE_PS4_MAX_REGS], out;
        switch (ins->op) {
        case IR_NOP: continue;
        case IR_MOV: out = a; break;
        case IR_LOAD_IMM: case IR_LOAD_PARAM: out = TRUE_VALUE; break;
        case IR_MOD_I_IMM: out = REMAINDER; break;
        case IR_ADD_I: case IR_SUB_I: case IR_MUL_I: out = a || b ? MIXED : TRUE_VALUE; break;
        default: out = a ? MIXED : TRUE_VALUE; break;
        }
        kind[ins->dst % COVE_PS4_MAX_REGS] = out;
    }
    for (int r = 0; r < REGS; r++) {
        if (!(live >> r & 1)) continue;
        if (kind[r] == MIXED) after = -2;
        if (after >= 0 && kind[r] == REMAINDER) after |= 1 << r;
    }
    return t->next[before] = (int16_t)after;
}

/* Whether two templates do the same, among 16-bit integers. */
static int same(const template_t *a, const template_t *b) {
    if (a->len != b->len || a->modulus != b->modulus) return 0;
    for (uint32_t k = 0; k < a->len; k++) {
        cove_ir_inst_t p = a->insts[k], q = b->insts[k];
        if (!a->modulus && p.op == IR_MOD_I_IMM) { p.op = IR_AND_I_IMM; p.imm--; }
        if (!b->modulus && q.op == IR_MOD_I_IMM) { q.op = IR_AND_I_IMM; q.imm--; }
        if (memcmp(&p, &q, sizeof p)) return 0;
    }
    return 1;
}

static uint32_t bits_for(uint64_t most) {
    uint32_t n = 0;
    while (most >> n) n++;
    return n;
}

/* Packs the steps of a run into a word each. 0 if they need more. */
static int pack_run(const template_t *all, const uint8_t *twin, const cove_param_step_t *steps, uint32_t begin, cove_range_run_t *run, uint32_t *packed) {
    range_t span[3] = { { INT32_MAX, INT32_MIN }, { INT32_MAX, INT32_MIN }, { INT32_MAX, INT32_MIN } };
    uint8_t takes[COVE_PS4_MAX_TEMPLATES] = { 0 };
    uint32_t all_bits;

    for (uint32_t i = begin; i < run->end; i++) {
        uint32_t t = steps[i].tmpl_id;
        const uint32_t p[3] = { steps[i].p0, steps[i].p1, steps[i].p2 };
        if (!takes[t]) {
            takes[t] = 8;
            for (uint32_t k = 0; k < all[t].len; k++) {
                if (all[t].insts[k].op != IR_LOAD_PARAM) continue;
                if (all[t].insts[k].src1 > 2) return 0;
                takes[t] |= 1 << all[t].insts[k].src1;
            }
            run->templates |= 1u << twin[t];
        }
        for (int k = 0; k < 3; k++) {
            if (!(takes[t] >> k & 1)) continue;
            span[k].lo = least(span[k].lo, (int32_t)p[k]);
            span[k].hi = most_of(span[k].hi, (int32_t)p[k]);
        }
    }
    run->id_bits = bits_for(COVE_PS4_MAX_TEMPLATES - 1);
    all_bits = run->id_bits;
    for (int k = 0; k < 3; k++) {
        if (span[k].lo > span[k].hi) span[k] = (range_t){ 0, 0 };
        /* Nothing to take off is less work. */
        if (span[k].lo > 0 && bits_for(span[k].hi) == bits_for(span[k].hi - span[k].lo)) span[k].lo = 0;
        run->least[k] = (int32_t)span[k].lo;
        run->bits[k] = bits_for((uint64_t)(span[k].hi - span[k].lo));
        all_bits += run->bits[k];
    }
    if (all_bits > 32) return 0;
    for (uint32_t i = begin; i < run->end; i++) {
        uint32_t t = steps[i].tmpl_id, word = twin[t], at = run->id_bits;
        const uint32_t p[3] = { steps[i].p0, steps[i].p1, steps[i].p2 };
        for (int k = 0; k < 3; k++) {
            if ((takes[t] >> k & 1) && run->bits[k]) word |= (p[k] - (uint32_t)run->least[k]) << at;
            at += run->bits[k];
        }
        packed[i] = word;
    }
    return 1;
}

int cove_ps4_plan_ranges(const cove_ps4_program_t *prog, uint32_t loop_pc, uint32_t main_end, cove_range_plan_t *plan, uint32_t *packed) {
    const cove_param_loop_meta_t *pl = &prog->param_loops[0];
    const cove_param_step_t *steps = &prog->param_steps[pl->step_offset];
    int64_t zero[REGS] = { 0 }, most[REGS] = { 0 };
    uint64_t used = 0, written = 0;
    uint32_t live, before = 0;
    uint8_t twin[COVE_PS4_MAX_TEMPLATES];
    template_t *all;
    int fits = 0, changed = 1;

    memset(plan, 0, sizeof *plan);
    if (pl->template_count == 0 || pl->template_count > COVE_PS4_MAX_TEMPLATES || pl->step_count == 0) return 0;
    all = calloc(pl->template_count, sizeof *all);
    if (!all) return 0;

    for (uint32_t t = 0; t < pl->template_count; t++) {
        uint64_t own = 0;
        all[t].insts = &prog->insts[pl->tmpl_pc[t]];
        all[t].len = pl->tmpl_len[t];
        for (int k = 0; k < 4; k++) all[t].param[k] = (range_t){ INT32_MAX, INT32_MIN };
        for (int k = 0; k < 1 << REGS; k++) all[t].next[k] = -1;
        for (uint32_t k = 0; k < all[t].len; k++) {
            uint64_t reads, writes;
            cove_ps4_inst_masks(&all[t].insts[k], &reads, &writes);
            used |= reads & ~own;
            own |= writes;
        }
        written |= own;
    }
    /* What no round changes keeps its place. */
    if (used & ~written) goto done;
    for (uint32_t pc = loop_pc + 1; pc < main_end; pc++) {
        uint64_t reads, writes;
        cove_ps4_inst_masks(&prog->insts[pc], &reads, &writes);
        used |= reads & written;
    }
    for (int i = 0; i < prog->n; i++) used |= (1ULL << prog->out_regs[i]) & written;
    if (used >> REGS) goto done;
    live = (uint32_t)used;

    for (uint32_t i = 0; i < pl->step_count; i++) {
        const uint32_t p[3] = { steps[i].p0, steps[i].p1, steps[i].p2 };
        if (steps[i].tmpl_id >= pl->template_count) goto done;
        for (int k = 0; k < 3; k++) {
            range_t *r = &all[steps[i].tmpl_id].param[k];
            r->lo = least(r->lo, (int32_t)p[k]);
            r->hi = most_of(r->hi, (int32_t)p[k]);
        }
    }

    /* The least bounds that no round leaves. */
    for (int round = 0; changed; round++) {
        changed = 0;
        if (round == 100) goto done;
        for (uint32_t t = 0; t < pl->template_count; t++) {
            ranges_t s;
            if (all[t].param[0].lo > all[t].param[0].hi) continue; /* never used */
            begin(&s, &all[t], live, zero, most);
            for (uint32_t k = 0; k < all[t].len; k++)
                if (!step(&s, &all[t].insts[k], 0)) goto done;
            for (int r = 0; r < REGS; r++) {
                if (!(live >> r & 1)) continue;
                if (s.reg[r].lo < 0 || s.reg[r].hi >= EXACT_FLOAT) goto done;
                if (s.reg[r].hi > most[r]) {
                    most[r] = s.reg[r].hi;
                    changed = 1;
                }
            }
        }
    }

    for (uint32_t t = 0; t < pl->template_count; t++) {
        int narrow = 1;
        if (all[t].param[0].lo > all[t].param[0].hi) continue;
        for (int r = 0; r < REGS; r++) narrow &= most[r] < 1 << 16;
        if (narrow && only_low_bits(&all[t], live, zero, most)) all[t].modulus = 0;
        else if (!only_remainders(&all[t], live, zero, most, &all[t].modulus)) goto done;
    }

    for (uint32_t i = 0; i < pl->step_count; i++) {
        template_t *t = &all[steps[i].tmpl_id];
        cove_range_run_t *run = plan->count ? &plan->runs[plan->count - 1] : NULL;
        if (!run || run->modulus != (uint32_t)t->modulus) {
            if (plan->count == COVE_PS4_MAX_RUNS) goto done;
            run = &plan->runs[plan->count++];
            run->modulus = (uint32_t)t->modulus;
            before = 0;
        }
        if (t->modulus) {
            int after = remainders_after(t, live, before);
            if (after < 0) goto done;
            before = (uint32_t)after;
        }
        run->end = i + 1;
        run->remainders = before;
    }
    for (uint32_t t = 0; t < pl->template_count; t++) {
        uint32_t first = 0;
        while (!same(&all[first], &all[t])) first++;
        twin[t] = (uint8_t)first;
    }
    for (uint32_t i = 0; i < plan->count; i++)
        if (!pack_run(all, twin, steps, i ? plan->runs[i - 1].end : 0, &plan->runs[i], packed)) goto done;
    plan->live = live;
    /* 16-bit rounds never move bits down, so these decide themselves. */
    for (int r = 0; r < REGS; r++) {
        plan->most[r] = (uint32_t)most[r];
        while (plan->decisive < most[r]) plan->decisive = plan->decisive * 2 + 1;
    }
    fits = 1;
done:
    free(all);
    if (!fits) plan->count = 0;
    return fits;
}
