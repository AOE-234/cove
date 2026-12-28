#include "cove_metal_ps4_internal.h"

#include <ctype.h>
#include <float.h>
#include <limits.h>
#include <math.h>
#include <pthread.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define COVE_FZ_RADIAN 57.2957795f

/* ============================================================================
 * 1. Exact MuPDF / ISO 32000 §7.10.5 Math Helpers (UB-free)
 * ============================================================================ */

static inline uint32_t f2u(float f) {
    uint32_t u;
    memcpy(&u, &f, 4);
    return u;
}

static inline float u2f(uint32_t u) {
    float f;
    memcpy(&f, &u, 4);
    return f;
}

static inline float ps_clampf(float x, float lo, float hi) {
    return x < lo ? lo : (x > hi ? hi : x);
}

static inline float ps_sanitize_real(float x) {
    if (isnan(x)) return 1.0f;
    return ps_clampf(x, -FLT_MAX, FLT_MAX);
}

static inline int32_t ps_f2i(float f) {
    if (isnan(f)) return 0;
    if (f >= 2147483648.0f) return INT32_MAX;
    if (f <= -2147483648.0f) return INT32_MIN;
    return (int32_t)f;
}

static inline int32_t ps_absi(int32_t i) {
    return i < 0 ? (int32_t)(0u - (uint32_t)i) : i;
}

static inline int32_t ps_negi(int32_t i) {
    return (int32_t)(0u - (uint32_t)i);
}

static inline int32_t ps_addi(int32_t a, int32_t b) {
    return (int32_t)((uint32_t)a + (uint32_t)b);
}

static inline int32_t ps_subi(int32_t a, int32_t b) {
    return (int32_t)((uint32_t)a - (uint32_t)b);
}

static inline int32_t ps_muli(int32_t a, int32_t b) {
    return (int32_t)((uint32_t)a * (uint32_t)b);
}

static inline int32_t ps_idivi(int32_t a, int32_t b) {
    if (b == 0) return (a < 0) ? INT32_MIN : INT32_MAX;
    if (a == INT32_MIN && b == -1) return INT32_MAX;
    return a / b;
}

static inline int32_t ps_modi(int32_t a, int32_t b) {
    if (b == 0) return (a < 0) ? INT32_MIN : INT32_MAX;
    if (a == INT32_MIN && b == -1) return 0;
    return a % b;
}

static inline int32_t ps_bitshifti(int32_t a, int32_t s) {
    if (s > 0 && s < 32) return (int32_t)((uint32_t)a << s);
    if (s < 0 && s > -32) return (int32_t)((uint32_t)a >> (-s));
    return a;
}

static inline float ps_divf(float a, float b) {
    if (fabsf(b) >= FLT_EPSILON) return ps_sanitize_real(a / b);
    return ((a < 0.0f) ^ (b < 0.0f)) ? -FLT_MAX : FLT_MAX;
}

static inline float ps_atanf(float num, float den) {
    float r = atan2f(num, den) * COVE_FZ_RADIAN;
    if (r < 0.0f) r += 360.0f;
    return ps_sanitize_real(r);
}

static inline float ps_expf(float base, float ex) {
    if (base == 0.0f) {
        if (ex == 0.0f) return 1.0f;
        return ex > 0.0f ? 0.0f : FLT_MAX;
    }
    return ps_sanitize_real(powf(base, ex));
}

static inline float ps_roundf(float r) {
    return ps_sanitize_real((r >= 0.0f) ? floorf(r + 0.5f) : ceilf(r - 0.5f));
}

static inline float ps_truncf(float r) {
    return ps_sanitize_real((r >= 0.0f) ? floorf(r) : ceilf(r));
}

/* Exact unsigned magic multiplier for 0 <= n <= 2^31-1 and d >= 2. */
static void compute_u31_div_magic(uint32_t d, uint32_t *out_magic, uint32_t *out_shift) {
    uint32_t s = (d <= 1u) ? 0u : (uint32_t)(31 - __builtin_clz(d - 1u));
    uint64_t num = 1ULL << (32u + s);
    uint64_t m = (num / (uint64_t)d) + 1ULL;
    *out_magic = (uint32_t)m;
    *out_shift = s;
}

/* ============================================================================
 * 2. ISO 32000 §7.10.5 PostScript Calculator Text Parser
 * ============================================================================ */

static const char *const k_ps_op_names[COVE_PS_OP_COUNT] = {
    "abs", "add", "and", "atan", "bitshift", "ceiling", "copy",
    "cos", "cvi", "cvr", "div", "dup", "eq", "exch", "exp",
    "false", "floor", "ge", "gt", "idiv", "if", "ifelse", "index", "le", "ln",
    "log", "lt", "mod", "mul", "ne", "neg", "not", "or", "pop", "return",
    "roll", "round", "sin", "sqrt", "sub", "true", "truncate", "xor"
};

/* No name has more than eight letters, so a word is compared as one number. */
static uint64_t g_op_words[256];
static uint8_t g_op_numbers[256];
static pthread_once_t g_ops_once = PTHREAD_ONCE_INIT;

static inline uint32_t op_slot(uint64_t word) {
    return (uint32_t)((word * 0x9E3779B97F4A7C15ULL) >> 56);
}

static void fill_ops(void) {
    for (int i = 0; i < COVE_PS_OP_COUNT; i++) {
        uint64_t word = 0;
        memcpy(&word, k_ps_op_names[i], strlen(k_ps_op_names[i]));
        uint32_t at = op_slot(word);
        while (g_op_words[at]) at = (at + 1) & 255;
        g_op_words[at] = word;
        g_op_numbers[at] = (uint8_t)i;
    }
}

static int lookup_ps_op(const char *s, size_t len) {
    uint64_t word = 0;
    if (len > sizeof word) return -1;
    for (size_t i = 0; i < len; i++) word |= (uint64_t)(uint8_t)s[i] << 8 * i;
    for (uint32_t at = op_slot(word); g_op_words[at]; at = (at + 1) & 255)
        if (g_op_words[at] == word) return g_op_numbers[at];
    return -1;
}

typedef struct {
    const char *src;
    size_t      len;
    size_t      pos;
    cove_ps4_tok_t *toks;
    size_t      count;
    size_t      cap;
    int         err;
} ps_parser_t;

static int parser_reserve(ps_parser_t *p, size_t need) {
    if (need <= p->cap) return 1;
    size_t ncap = p->cap ? p->cap * 2 : 256;
    while (ncap < need) ncap *= 2;
    cove_ps4_tok_t *nt = (cove_ps4_tok_t *)realloc(p->toks, ncap * sizeof(cove_ps4_tok_t));
    if (!nt) { p->err = 1; return 0; }
    p->toks = nt;
    p->cap = ncap;
    return 1;
}

static void parser_skip_ws(ps_parser_t *p) {
    while (p->pos < p->len) {
        unsigned char c = (unsigned char)p->src[p->pos];
        if (c == '%') {
            while (p->pos < p->len && p->src[p->pos] != '\n' && p->src[p->pos] != '\r')
                p->pos++;
        } else if (c <= ' ') {
            p->pos++;
        } else {
            break;
        }
    }
}

typedef enum {
    LTOK_EOF = 0,
    LTOK_LBRACE,
    LTOK_RBRACE,
    LTOK_INT,
    LTOK_REAL,
    LTOK_WORD
} ltok_kind_t;

typedef struct {
    ltok_kind_t kind;
    int32_t     ival;
    float       fval;
    const char *word;
    size_t      wlen;
} ltok_t;

static inline int ends_word(unsigned char ch) {
    return ch <= ' ' || ch == '{' || ch == '}' || ch == '%';
}

/* A number of up to 15 digits, with a point or not. 0 if it is something else, or a real that
 * dividing might round otherwise than strtof does. */
static int plain_number(const char *w, size_t len, ltok_t *t) {
    static const double tens[] = { 1, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9, 1e10, 1e11, 1e12, 1e13, 1e14, 1e15 };
    const int neg = len > 0 && w[0] == '-';
    const char *p = w + (len > 0 && (w[0] == '-' || w[0] == '+')), *end = w + len, *point = NULL;
    int64_t v = 0;
    if (p == end || end - p > 15) return 0;
    for (const char *q = p; q < end; q++) {
        if (*q >= '0' && *q <= '9') v = v * 10 + (*q - '0');
        else if (*q == '.' && !point && end - p > 1) point = q;
        else return 0;
    }
    if (!point) {
        if (v > INT32_MAX) return 0;
        t->kind = LTOK_INT;
        t->ival = (int32_t)(neg ? -v : v);
        return 1;
    }
    const double exact = (double)v / tens[end - point - 1];
    uint64_t bits;
    memcpy(&bits, &exact, sizeof bits);
    if (v == 0 || exact < 1e-30 || (bits & 0x1fffffff) == 0x10000000) return 0;
    t->kind = LTOK_REAL;
    t->fval = (float)(neg ? -exact : exact);
    return 1;
}

static ltok_t parser_next(ps_parser_t *p) {
    ltok_t t = { LTOK_EOF, 0, 0, NULL, 0 };
    parser_skip_ws(p);
    if (p->pos >= p->len) return t;
    char c = p->src[p->pos];
    if (c == '{') { p->pos++; t.kind = LTOK_LBRACE; return t; }
    if (c == '}') { p->pos++; t.kind = LTOK_RBRACE; return t; }

    const char *w = p->src + p->pos, *end = p->src + p->len, *q = w + 1;
    while (q < end && !ends_word((unsigned char)*q)) q++;
    const size_t wlen = (size_t)(q - w);
    p->pos += wlen;
    if (c >= 'a' && c <= 'z') {
        t.kind = LTOK_WORD;
        t.word = w;
        t.wlen = wlen;
        return t;
    }
    if (plain_number(w, wlen, &t)) return t;

    /* Check if numeric (integer or real) */
    size_t i = 0;
    if (i < wlen && (w[i] == '+' || w[i] == '-')) i++;
    int has_digit = 0, has_dot = 0, has_exp = 0, is_num = 1;
    for (; i < wlen; i++) {
        char ch = w[i];
        if (ch >= '0' && ch <= '9') {
            has_digit = 1;
        } else if (ch == '.' && !has_dot && !has_exp) {
            has_dot = 1;
        } else if ((ch == 'e' || ch == 'E') && has_digit && !has_exp) {
            has_exp = 1;
            has_digit = 0;
            if (i + 1 < wlen && (w[i + 1] == '+' || w[i + 1] == '-')) i++;
        } else {
            is_num = 0;
            break;
        }
    }
    if (is_num && has_digit && wlen < 120) {
        char buf[128];
        memcpy(buf, w, wlen);
        buf[wlen] = '\0';
        if (!has_dot && !has_exp) {
            char *endp = NULL;
            long long v = strtoll(buf, &endp, 10);
            if (endp == buf + wlen && v >= INT32_MIN && v <= INT32_MAX) {
                t.kind = LTOK_INT;
                t.ival = (int32_t)v;
                return t;
            }
        }
        t.kind = LTOK_REAL;
        t.fval = strtof(buf, NULL);
        return t;
    }
    t.kind = LTOK_WORD;
    t.word = w;
    t.wlen = wlen;
    return t;
}

static int parse_block(ps_parser_t *p, int depth) {
    if (depth > 100) { p->err = 1; return 0; }
    for (;;) {
        ltok_t tok = parser_next(p);
        switch (tok.kind) {
        case LTOK_EOF:
            p->err = 1;
            return 0;
        case LTOK_INT:
            if (!parser_reserve(p, p->count + 1)) return 0;
            p->toks[p->count].type = COVE_PS_TOK_INT;
            p->toks[p->count].u.i = tok.ival;
            p->count++;
            break;
        case LTOK_REAL:
            if (!parser_reserve(p, p->count + 1)) return 0;
            p->toks[p->count].type = COVE_PS_TOK_REAL;
            p->toks[p->count].u.f = tok.fval;
            p->count++;
            break;
        case LTOK_RBRACE:
            if (!parser_reserve(p, p->count + 1)) return 0;
            p->toks[p->count].type = COVE_PS_TOK_OPERATOR;
            p->toks[p->count].u.op = COVE_PS_OP_RETURN;
            p->count++;
            return 1;
        case LTOK_LBRACE: {
            size_t opptr = p->count;
            if (!parser_reserve(p, opptr + 4)) return 0;
            memset(&p->toks[opptr], 0, 4 * sizeof(cove_ps4_tok_t));
            p->count += 4;
            size_t ifptr = p->count;
            if (!parse_block(p, depth + 1)) return 0;

            ltok_t next = parser_next(p);
            int32_t elseptr = -1;
            if (next.kind == LTOK_LBRACE) {
                elseptr = (int32_t)p->count;
                if (!parse_block(p, depth + 1)) return 0;
                next = parser_next(p);
            }
            if (next.kind != LTOK_WORD) { p->err = 1; return 0; }
            if (next.wlen == 2 && memcmp(next.word, "if", 2) == 0) {
                if (elseptr >= 0) { p->err = 1; return 0; }
                p->toks[opptr].type = COVE_PS_TOK_OPERATOR;
                p->toks[opptr].u.op = COVE_PS_OP_IF;
                p->toks[opptr + 2].type = COVE_PS_TOK_BLOCK;
                p->toks[opptr + 2].u.block = (int32_t)ifptr;
                p->toks[opptr + 3].type = COVE_PS_TOK_BLOCK;
                p->toks[opptr + 3].u.block = (int32_t)p->count;
            } else if (next.wlen == 6 && memcmp(next.word, "ifelse", 6) == 0) {
                if (elseptr < 0) { p->err = 1; return 0; }
                p->toks[opptr].type = COVE_PS_TOK_OPERATOR;
                p->toks[opptr].u.op = COVE_PS_OP_IFELSE;
                p->toks[opptr + 1].type = COVE_PS_TOK_BLOCK;
                p->toks[opptr + 1].u.block = elseptr;
                p->toks[opptr + 2].type = COVE_PS_TOK_BLOCK;
                p->toks[opptr + 2].u.block = (int32_t)ifptr;
                p->toks[opptr + 3].type = COVE_PS_TOK_BLOCK;
                p->toks[opptr + 3].u.block = (int32_t)p->count;
            } else {
                p->err = 1;
                return 0;
            }
            break;
        }
        case LTOK_WORD: {
            int op = lookup_ps_op(tok.word, tok.wlen);
            if (op < 0 || op == COVE_PS_OP_IF || op == COVE_PS_OP_IFELSE || op == COVE_PS_OP_RETURN) {
                p->err = 1;
                return 0;
            }
            if (!parser_reserve(p, p->count + 1)) return 0;
            if (op == COVE_PS_OP_TRUE) {
                p->toks[p->count].type = COVE_PS_TOK_BOOL;
                p->toks[p->count].u.b = 1;
            } else if (op == COVE_PS_OP_FALSE) {
                p->toks[p->count].type = COVE_PS_TOK_BOOL;
                p->toks[p->count].u.b = 0;
            } else {
                p->toks[p->count].type = COVE_PS_TOK_OPERATOR;
                p->toks[p->count].u.op = op;
            }
            p->count++;
            break;
        }
        }
    }
}

int cove_ps4_parse_text_to_tokens(
    const char      *ps_source,
    size_t           ps_len,
    cove_ps4_tok_t **out_tokens,
    size_t          *out_count)
{
    if (!ps_source || !out_tokens || !out_count) return 0;
    pthread_once(&g_ops_once, fill_ops);
    ps_parser_t p;
    memset(&p, 0, sizeof(p));
    p.src = ps_source;
    p.len = ps_len;
    parser_reserve(&p, ps_len / 3); /* so many words fit in */
    ltok_t first = parser_next(&p);
    if (first.kind != LTOK_LBRACE) {
        free(p.toks);
        return 0;
    }
    if (!parse_block(&p, 0) || p.err) {
        free(p.toks);
        return 0;
    }
    *out_tokens = p.toks;
    *out_count = p.count;
    return 1;
}

/* ============================================================================
 * 3. Reference Scalar C ISO 32000 §7.10.5 Evaluator (matches pdf-function.c)
 * ============================================================================ */

typedef struct {
    cove_ps4_tok_t stack[100];
    int sp;
} ref_stack_t;

static inline int ref_overflow(const ref_stack_t *st, int n) {
    return n < 0 || st->sp + n >= 100;
}
static inline int ref_underflow(const ref_stack_t *st, int n) {
    return n < 0 || n > st->sp;
}
static inline int ref_is_type(const ref_stack_t *st, int t) {
    return !ref_underflow(st, 1) && st->stack[st->sp - 1].type == t;
}
static inline int ref_is_type2(const ref_stack_t *st, int t) {
    return !ref_underflow(st, 2) &&
           st->stack[st->sp - 1].type == t &&
           st->stack[st->sp - 2].type == t;
}
static inline void ref_push_bool(ref_stack_t *st, int b) {
    if (!ref_overflow(st, 1)) {
        st->stack[st->sp].type = COVE_PS_TOK_BOOL;
        st->stack[st->sp].u.b = b ? 1 : 0;
        st->sp++;
    }
}
static inline void ref_push_int(ref_stack_t *st, int32_t v) {
    if (!ref_overflow(st, 1)) {
        st->stack[st->sp].type = COVE_PS_TOK_INT;
        st->stack[st->sp].u.i = v;
        st->sp++;
    }
}
static inline void ref_push_real(ref_stack_t *st, float v) {
    if (!ref_overflow(st, 1)) {
        st->stack[st->sp].type = COVE_PS_TOK_REAL;
        st->stack[st->sp].u.f = ps_sanitize_real(v);
        st->sp++;
    }
}
static inline int ref_pop_bool(ref_stack_t *st) {
    if (!ref_underflow(st, 1) && ref_is_type(st, COVE_PS_TOK_BOOL))
        return st->stack[--st->sp].u.b;
    return 0;
}
static inline int32_t ref_pop_int(ref_stack_t *st) {
    if (!ref_underflow(st, 1)) {
        if (ref_is_type(st, COVE_PS_TOK_INT)) return st->stack[--st->sp].u.i;
        if (ref_is_type(st, COVE_PS_TOK_REAL)) return ps_f2i(st->stack[--st->sp].u.f);
    }
    return 0;
}
static inline float ref_pop_real(ref_stack_t *st) {
    if (!ref_underflow(st, 1)) {
        if (ref_is_type(st, COVE_PS_TOK_INT)) return (float)st->stack[--st->sp].u.i;
        if (ref_is_type(st, COVE_PS_TOK_REAL)) return st->stack[--st->sp].u.f;
    }
    return 0.0f;
}
static void ref_copy(ref_stack_t *st, int n) {
    if (!ref_underflow(st, n) && !ref_overflow(st, n)) {
        memcpy(st->stack + st->sp, st->stack + st->sp - n, (size_t)n * sizeof(cove_ps4_tok_t));
        st->sp += n;
    }
}
static void ref_roll(ref_stack_t *st, int n, int j) {
    if (ref_underflow(st, n) || j == 0 || n <= 0) return;
    if (j >= 0) j %= n;
    else {
        j = (-j) % n;
        if (j != 0) j = n - j;
    }
    if (j == 0) return;
    cove_ps4_tok_t tmp[100];
    int base = st->sp - n;
    for (int i = 0; i < n; i++) tmp[(i + j) % n] = st->stack[base + i];
    memcpy(st->stack + base, tmp, (size_t)n * sizeof(cove_ps4_tok_t));
}
static void ref_index(ref_stack_t *st, int n) {
    if (!ref_overflow(st, 1) && !ref_underflow(st, n + 1)) {
        st->stack[st->sp] = st->stack[st->sp - n - 1];
        st->sp++;
    }
}

static void ref_run(const cove_ps4_tok_t *code, size_t len, ref_stack_t *st, int pc, int depth) {
    if (depth > 105) return;
    while (pc >= 0 && (size_t)pc < len) {
        cove_ps4_tok_t tok = code[pc++];
        if (tok.type == COVE_PS_TOK_INT) { ref_push_int(st, tok.u.i); continue; }
        if (tok.type == COVE_PS_TOK_REAL) { ref_push_real(st, tok.u.f); continue; }
        if (tok.type == COVE_PS_TOK_BOOL) { ref_push_bool(st, tok.u.b); continue; }
        if (tok.type != COVE_PS_TOK_OPERATOR) return;

        switch (tok.u.op) {
        case COVE_PS_OP_ABS:
            if (ref_is_type(st, COVE_PS_TOK_INT)) ref_push_int(st, ps_absi(ref_pop_int(st)));
            else ref_push_real(st, fabsf(ref_pop_real(st)));
            break;
        case COVE_PS_OP_ADD:
            if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_int(st, ps_addi(a, b));
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_real(st, a + b);
            }
            break;
        case COVE_PS_OP_AND:
            if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_int(st, a & b);
            } else {
                int b = ref_pop_bool(st), a = ref_pop_bool(st);
                ref_push_bool(st, a && b);
            }
            break;
        case COVE_PS_OP_ATAN: {
            float den = ref_pop_real(st), num = ref_pop_real(st);
            ref_push_real(st, ps_atanf(num, den));
            break;
        }
        case COVE_PS_OP_BITSHIFT: {
            int32_t s = ref_pop_int(st), a = ref_pop_int(st);
            ref_push_int(st, ps_bitshifti(a, s));
            break;
        }
        case COVE_PS_OP_CEILING:
            ref_push_real(st, ceilf(ref_pop_real(st)));
            break;
        case COVE_PS_OP_COPY:
            ref_copy(st, ref_pop_int(st));
            break;
        case COVE_PS_OP_COS:
            ref_push_real(st, cosf(ref_pop_real(st) / COVE_FZ_RADIAN));
            break;
        case COVE_PS_OP_CVI:
            ref_push_int(st, ref_pop_int(st));
            break;
        case COVE_PS_OP_CVR:
            ref_push_real(st, ref_pop_real(st));
            break;
        case COVE_PS_OP_DIV: {
            float b = ref_pop_real(st), a = ref_pop_real(st);
            ref_push_real(st, ps_divf(a, b));
            break;
        }
        case COVE_PS_OP_DUP:
            ref_copy(st, 1);
            break;
        case COVE_PS_OP_EQ:
            if (ref_is_type2(st, COVE_PS_TOK_BOOL)) {
                int b = ref_pop_bool(st), a = ref_pop_bool(st);
                ref_push_bool(st, a == b);
            } else if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_bool(st, a == b);
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_bool(st, a == b);
            }
            break;
        case COVE_PS_OP_EXCH:
            ref_roll(st, 2, 1);
            break;
        case COVE_PS_OP_EXP: {
            float b = ref_pop_real(st), a = ref_pop_real(st);
            ref_push_real(st, ps_expf(a, b));
            break;
        }
        case COVE_PS_OP_FALSE:
            ref_push_bool(st, 0);
            break;
        case COVE_PS_OP_FLOOR:
            ref_push_real(st, floorf(ref_pop_real(st)));
            break;
        case COVE_PS_OP_GE:
            if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_bool(st, a >= b);
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_bool(st, a >= b);
            }
            break;
        case COVE_PS_OP_GT:
            if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_bool(st, a > b);
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_bool(st, a > b);
            }
            break;
        case COVE_PS_OP_IDIV: {
            int32_t b = ref_pop_int(st), a = ref_pop_int(st);
            ref_push_int(st, ps_idivi(a, b));
            break;
        }
        case COVE_PS_OP_INDEX:
            ref_index(st, ref_pop_int(st));
            break;
        case COVE_PS_OP_LE:
            if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_bool(st, a <= b);
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_bool(st, a <= b);
            }
            break;
        case COVE_PS_OP_LN:
            ref_push_real(st, logf(ref_pop_real(st)));
            break;
        case COVE_PS_OP_LOG:
            ref_push_real(st, log10f(ref_pop_real(st)));
            break;
        case COVE_PS_OP_LT:
            if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_bool(st, a < b);
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_bool(st, a < b);
            }
            break;
        case COVE_PS_OP_MOD: {
            int32_t b = ref_pop_int(st), a = ref_pop_int(st);
            ref_push_int(st, ps_modi(a, b));
            break;
        }
        case COVE_PS_OP_MUL:
            if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_int(st, ps_muli(a, b));
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_real(st, a * b);
            }
            break;
        case COVE_PS_OP_NE:
            if (ref_is_type2(st, COVE_PS_TOK_BOOL)) {
                int b = ref_pop_bool(st), a = ref_pop_bool(st);
                ref_push_bool(st, a != b);
            } else if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_bool(st, a != b);
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_bool(st, a != b);
            }
            break;
        case COVE_PS_OP_NEG:
            if (ref_is_type(st, COVE_PS_TOK_INT)) ref_push_int(st, ps_negi(ref_pop_int(st)));
            else ref_push_real(st, -ref_pop_real(st));
            break;
        case COVE_PS_OP_NOT:
            if (ref_is_type(st, COVE_PS_TOK_BOOL)) ref_push_bool(st, !ref_pop_bool(st));
            else ref_push_int(st, ~ref_pop_int(st));
            break;
        case COVE_PS_OP_OR:
            if (ref_is_type2(st, COVE_PS_TOK_BOOL)) {
                int b = ref_pop_bool(st), a = ref_pop_bool(st);
                ref_push_bool(st, a || b);
            } else {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_int(st, a | b);
            }
            break;
        case COVE_PS_OP_POP:
            if (!ref_underflow(st, 1)) st->sp--;
            break;
        case COVE_PS_OP_ROLL: {
            int32_t j = ref_pop_int(st), n = ref_pop_int(st);
            ref_roll(st, n, j);
            break;
        }
        case COVE_PS_OP_ROUND:
            if (!ref_is_type(st, COVE_PS_TOK_INT))
                ref_push_real(st, ps_roundf(ref_pop_real(st)));
            break;
        case COVE_PS_OP_SIN:
            ref_push_real(st, sinf(ref_pop_real(st) / COVE_FZ_RADIAN));
            break;
        case COVE_PS_OP_SQRT:
            ref_push_real(st, sqrtf(ref_pop_real(st)));
            break;
        case COVE_PS_OP_SUB:
            if (ref_is_type2(st, COVE_PS_TOK_INT)) {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_int(st, ps_subi(a, b));
            } else {
                float b = ref_pop_real(st), a = ref_pop_real(st);
                ref_push_real(st, a - b);
            }
            break;
        case COVE_PS_OP_TRUE:
            ref_push_bool(st, 1);
            break;
        case COVE_PS_OP_TRUNCATE:
            if (!ref_is_type(st, COVE_PS_TOK_INT))
                ref_push_real(st, ps_truncf(ref_pop_real(st)));
            break;
        case COVE_PS_OP_XOR:
            if (ref_is_type2(st, COVE_PS_TOK_BOOL)) {
                int b = ref_pop_bool(st), a = ref_pop_bool(st);
                ref_push_bool(st, a ^ b);
            } else {
                int32_t b = ref_pop_int(st), a = ref_pop_int(st);
                ref_push_int(st, a ^ b);
            }
            break;
        case COVE_PS_OP_IF: {
            int cond = ref_pop_bool(st);
            if ((size_t)(pc + 2) >= len) return;
            if (cond) ref_run(code, len, st, code[pc + 1].u.block, depth + 1);
            pc = code[pc + 2].u.block;
            break;
        }
        case COVE_PS_OP_IFELSE: {
            int cond = ref_pop_bool(st);
            if ((size_t)(pc + 2) >= len) return;
            if (cond) ref_run(code, len, st, code[pc + 1].u.block, depth + 1);
            else ref_run(code, len, st, code[pc + 0].u.block, depth + 1);
            pc = code[pc + 2].u.block;
            break;
        }
        case COVE_PS_OP_RETURN:
            return;
        default:
            return;
        }
    }
}

int cove_ps4_eval_tokens_ref(
    const cove_ps4_tok_t *tokens,
    size_t                token_count,
    int                   m,
    int                   n,
    const float          *domain,
    const float          *range,
    const float          *in_vals,
    float                *out_vals)
{
    if (!tokens || token_count == 0 || m <= 0 || m > COVE_PS4_MAX_IO ||
        n <= 0 || n > COVE_PS4_MAX_IO || !in_vals || !out_vals)
        return 0;
    ref_stack_t st;
    memset(&st, 0, sizeof(st));
    for (int i = 0; i < m; i++) {
        float x = domain ? ps_clampf(in_vals[i], domain[2 * i], domain[2 * i + 1]) : in_vals[i];
        ref_push_real(&st, x);
    }
    ref_run(tokens, token_count, &st, 0, 0);
    for (int i = n - 1; i >= 0; i--) {
        float x = ref_pop_real(&st);
        out_vals[i] = range ? ps_clampf(x, range[2 * i], range[2 * i + 1]) : x;
    }
    return 1;
}

/* ============================================================================
 * 4. Symbolic Stack -> Canonical Flat Register-Bytecode Compiler
 * ============================================================================ */

typedef enum {
    VTYPE_BOOL = 0,
    VTYPE_INT  = 1,
    VTYPE_REAL = 2
} vtype_t;

typedef struct {
    vtype_t  type;
    uint8_t  is_const;
    uint8_t  reg;
    uint32_t cval; /* raw bits of bool/int/float when is_const == 1 */
} sym_val_t;

typedef struct {
    const cove_ps4_tok_t *tokens;
    size_t                tok_count;
    int                   m;
    int                   n;

    sym_val_t             stack[100];
    int                   sp;

    cove_ir_inst_t       *insts;
    uint32_t              inst_count;
    uint32_t              inst_cap;

    /* Straight-line checkpoint boundaries for parameterized-block rolling */
    uint32_t             *seg_marks;
    uint32_t              seg_mark_count;
    uint32_t              seg_mark_cap;

    uint32_t              max_reg_used;
    int                   in_branch_depth;
    int                   has_atan;
    int                   err;
} compiler_t;

static int comp_emit(compiler_t *c, uint8_t op, uint8_t dst, uint8_t s1, uint8_t s2, uint32_t imm) {
    if (c->err) return -1;
    if (c->inst_count >= c->inst_cap) {
        if (c->inst_cap > UINT32_MAX / 2) { c->err = 1; return -1; }
        uint32_t ncap = c->inst_cap ? c->inst_cap * 2 : 512;
        cove_ir_inst_t *ni = (cove_ir_inst_t *)realloc(c->insts, (size_t)ncap * sizeof(cove_ir_inst_t));
        if (!ni) { c->err = 1; return -1; }
        c->insts = ni;
        c->inst_cap = ncap;
    }
    uint32_t pc = c->inst_count++;
    c->insts[pc].op = op;
    c->insts[pc].dst = dst;
    c->insts[pc].src1 = s1;
    c->insts[pc].src2 = s2;
    c->insts[pc].imm = imm;
    if (dst < COVE_PS4_MAX_REGS && op != IR_JZ && op != IR_JMP && op != IR_RET &&
        op != IR_LOOP_BEGIN && op != IR_LOOP_END && op != IR_PARAM_LOOP) {
        if ((uint32_t)dst + 1 > c->max_reg_used) c->max_reg_used = (uint32_t)dst + 1;
    }
    return (int)pc;
}

static void comp_record_seg_mark(compiler_t *c, uint32_t pc) {
    if (c->err || c->in_branch_depth != 0) return;
    if (c->seg_mark_count > 0 && c->seg_marks[c->seg_mark_count - 1] == pc) return;
    if (c->seg_mark_count >= c->seg_mark_cap) {
        uint32_t ncap = c->seg_mark_cap ? c->seg_mark_cap * 2 : 256;
        uint32_t *nm = (uint32_t *)realloc(c->seg_marks, (size_t)ncap * sizeof(uint32_t));
        if (!nm) { c->err = 1; return; }
        c->seg_marks = nm;
        c->seg_mark_cap = ncap;
    }
    c->seg_marks[c->seg_mark_count++] = pc;
}

static uint64_t live_reg_mask(const compiler_t *c) {
    uint64_t mask = 0;
    for (int i = 0; i < c->sp; i++) {
        if (!c->stack[i].is_const) mask |= (1ULL << c->stack[i].reg);
    }
    return mask;
}

static int alloc_reg(compiler_t *c, uint64_t extra_busy) {
    uint64_t busy = live_reg_mask(c) | extra_busy;
    for (int r = 0; r < COVE_PS4_MAX_REGS; r++) {
        if (!(busy & (1ULL << r))) {
            if ((uint32_t)(r + 1) > c->max_reg_used) c->max_reg_used = (uint32_t)(r + 1);
            return r;
        }
    }
    c->err = 1;
    return 0;
}

static int reg_refcount_on_stack(const compiler_t *c, uint8_t r) {
    int cnt = 0;
    for (int i = 0; i < c->sp; i++) {
        if (!c->stack[i].is_const && c->stack[i].reg == r) cnt++;
    }
    return cnt;
}

static uint8_t materialize(compiler_t *c, sym_val_t *v, uint64_t extra_busy) {
    if (!v->is_const) return v->reg;
    int r = alloc_reg(c, extra_busy);
    comp_emit(c, IR_LOAD_IMM, (uint8_t)r, 0, 0, v->cval);
    v->is_const = 0;
    v->reg = (uint8_t)r;
    return (uint8_t)r;
}

/* Parallel register move: move src_vals[0..count-1] into dst_regs[0..count-1] safely. */
static void emit_parallel_assign(compiler_t *c, const uint8_t *dst_regs, const sym_val_t *src_vals, int count) {
    /* Track which registers still hold needed source values */
    int done[100];
    uint8_t cur_reg[100];
    uint8_t is_c[100];
    uint32_t cval[100];
    for (int i = 0; i < count; i++) {
        done[i] = 0;
        is_c[i] = src_vals[i].is_const;
        cur_reg[i] = src_vals[i].reg;
        cval[i] = src_vals[i].cval;
        if (!is_c[i] && cur_reg[i] == dst_regs[i]) done[i] = 1;
    }
    /* First assign all register-to-register moves with no conflict; break cycles with a temp reg */
    for (;;) {
        int progressed = 0;
        int remaining = 0;
        for (int i = 0; i < count; i++) {
            if (done[i] || is_c[i]) continue;
            remaining++;
            uint8_t dst = dst_regs[i];
            int conflict = 0;
            for (int j = 0; j < count; j++) {
                if (!done[j] && !is_c[j] && cur_reg[j] == dst && j != i) {
                    conflict = 1;
                    break;
                }
            }
            if (!conflict) {
                comp_emit(c, IR_MOV, dst, cur_reg[i], 0, 0);
                done[i] = 1;
                progressed = 1;
            }
        }
        if (remaining == 0) break;
        if (!progressed) {
            /* Break cycle: save one source into a temp register */
            uint64_t busy = 0;
            for (int i = 0; i < count; i++) {
                busy |= (1ULL << dst_regs[i]);
                if (!is_c[i]) busy |= (1ULL << cur_reg[i]);
            }
            int tmp = alloc_reg(c, busy);
            if (c->err) return;
            for (int i = 0; i < count; i++) {
                if (!done[i] && !is_c[i]) {
                    uint8_t old_r = cur_reg[i];
                    comp_emit(c, IR_MOV, (uint8_t)tmp, old_r, 0, 0);
                    for (int j = 0; j < count; j++) {
                        if (!done[j] && !is_c[j] && cur_reg[j] == old_r)
                            cur_reg[j] = (uint8_t)tmp;
                    }
                    break;
                }
            }
        }
    }
    /* Finally emit all constant loads */
    for (int i = 0; i < count; i++) {
        if (!done[i] && is_c[i]) {
            comp_emit(c, IR_LOAD_IMM, dst_regs[i], 0, 0, cval[i]);
            done[i] = 1;
        }
    }
}

/* Normalize stack[0..sp-1] to canonical registers [0, 1, ..., sp-1] */
static void canonicalize_stack_regs(compiler_t *c) {
    if (c->sp <= 0) return;
    int need = 0;
    uint8_t dst[100];
    for (int i = 0; i < c->sp; i++) {
        dst[i] = (uint8_t)i;
        if (c->stack[i].is_const || c->stack[i].reg != (uint8_t)i) need = 1;
    }
    if (!need) return;
    emit_parallel_assign(c, dst, c->stack, c->sp);
    for (int i = 0; i < c->sp; i++) {
        c->stack[i].is_const = 0;
        c->stack[i].reg = (uint8_t)i;
    }
}

static sym_val_t make_const_b(int b) {
    sym_val_t v = { VTYPE_BOOL, 1, 0, (uint32_t)(b ? 1 : 0) };
    return v;
}
static sym_val_t make_const_i(int32_t i) {
    sym_val_t v = { VTYPE_INT, 1, 0, (uint32_t)i };
    return v;
}
static sym_val_t make_const_f(float f) {
    sym_val_t v = { VTYPE_REAL, 1, 0, f2u(ps_sanitize_real(f)) };
    return v;
}
static sym_val_t make_reg(vtype_t t, uint8_t r) {
    sym_val_t v = { t, 0, r, 0 };
    return v;
}

static int sym_push(compiler_t *c, sym_val_t v) {
    if (c->sp >= 99) { c->err = 1; return 0; }
    c->stack[c->sp++] = v;
    return 1;
}

static int sym_pop(compiler_t *c, sym_val_t *out) {
    if (c->sp <= 0) { c->err = 1; return 0; }
    *out = c->stack[--c->sp];
    return 1;
}

static sym_val_t to_real(compiler_t *c, sym_val_t v, uint64_t extra_busy) {
    if (v.type == VTYPE_REAL) return v;
    if (v.type == VTYPE_BOOL) { c->err = 1; return make_const_f(0.0f); }
    if (v.is_const) return make_const_f((float)(int32_t)v.cval);
    int dst = alloc_reg(c, extra_busy | (1ULL << v.reg));
    comp_emit(c, IR_CVR_I, (uint8_t)dst, v.reg, 0, 0);
    return make_reg(VTYPE_REAL, (uint8_t)dst);
}

static sym_val_t to_int(compiler_t *c, sym_val_t v, uint64_t extra_busy) {
    if (v.type == VTYPE_INT) return v;
    if (v.type == VTYPE_BOOL) { c->err = 1; return make_const_i(0); }
    if (v.is_const) return make_const_i(ps_f2i(u2f(v.cval)));
    int dst = alloc_reg(c, extra_busy | (1ULL << v.reg));
    comp_emit(c, IR_CVI_F, (uint8_t)dst, v.reg, 0, 0);
    return make_reg(VTYPE_INT, (uint8_t)dst);
}

/* Forward decl */
static void compile_block(compiler_t *c, int pc, int depth);

static void compile_if_or_ifelse(compiler_t *c, int is_ifelse, int then_pc, int else_pc, int depth) {
    sym_val_t cond;
    if (!sym_pop(c, &cond)) return;
    if (cond.type != VTYPE_BOOL) { c->err = 1; return; }

    /* Compile-time constant condition! */
    if (cond.is_const) {
        if (cond.cval != 0) compile_block(c, then_pc, depth + 1);
        else if (is_ifelse) compile_block(c, else_pc, depth + 1);
        return;
    }

    /* Materialize any live stack constants before branching so entry state is register-backed.
     * Note: avoid mutating shared registers across branches by ensuring distinct entry regs for
     * distinct stack positions only if needed — actually keeping distinct regs per slot avoids
     * aliasing surprises when one slot is modified! */
    sym_val_t entry_stack[100];
    int entry_sp = c->sp;
    uint8_t entry_regs[100];
    uint64_t used_entry = (1ULL << cond.reg);
    for (int i = 0; i < entry_sp; i++) {
        if (c->stack[i].is_const) {
            int r = alloc_reg(c, used_entry);
            comp_emit(c, IR_LOAD_IMM, (uint8_t)r, 0, 0, c->stack[i].cval);
            c->stack[i].is_const = 0;
            c->stack[i].reg = (uint8_t)r;
        } else if (used_entry & (1ULL << c->stack[i].reg)) {
            /* Duplicate register on stack (e.g. from dup before if): give each slot its own reg
             * if modified, or copy now so join moves never collide. */
            int r = alloc_reg(c, used_entry);
            comp_emit(c, IR_MOV, (uint8_t)r, c->stack[i].reg, 0, 0);
            c->stack[i].reg = (uint8_t)r;
        }
        used_entry |= (1ULL << c->stack[i].reg);
        entry_stack[i] = c->stack[i];
        entry_regs[i] = c->stack[i].reg;
    }

    int jz_pc = comp_emit(c, IR_JZ, 0, cond.reg, 0, 0);
    if (c->err) return;

    c->in_branch_depth++;
    /* Compile THEN branch */
    compile_block(c, then_pc, depth + 1);
    if (c->err) return;
    int then_sp = c->sp;
    sym_val_t then_stack[100];
    memcpy(then_stack, c->stack, (size_t)then_sp * sizeof(sym_val_t));

    if (!is_ifelse) {
        if (then_sp != entry_sp) { c->err = 1; return; }
        /* Check if any slot needs type promotion (INT <-> REAL) across the if join */
        vtype_t join_types[100];
        int need_else_promo = 0;
        for (int i = 0; i < entry_sp; i++) {
            vtype_t t1 = entry_stack[i].type;
            vtype_t t2 = then_stack[i].type;
            if (t1 == t2) {
                join_types[i] = t1;
            } else if ((t1 == VTYPE_INT && t2 == VTYPE_REAL) || (t1 == VTYPE_REAL && t2 == VTYPE_INT)) {
                join_types[i] = VTYPE_REAL;
                if (t1 == VTYPE_INT) need_else_promo = 1;
            } else {
                c->err = 1;
                return;
            }
        }
        /* Convert any INT in then_stack to REAL if join_type is REAL */
        uint64_t busy = 0;
        for (int i = 0; i < entry_sp; i++) {
            busy |= (1ULL << entry_regs[i]);
            if (!then_stack[i].is_const) busy |= (1ULL << then_stack[i].reg);
        }
        for (int i = 0; i < entry_sp; i++) {
            if (then_stack[i].type != join_types[i]) {
                then_stack[i] = to_real(c, then_stack[i], busy);
                if (!then_stack[i].is_const) busy |= (1ULL << then_stack[i].reg);
            }
        }
        /* Move then_stack back into entry_regs */
        emit_parallel_assign(c, entry_regs, then_stack, entry_sp);
        if (need_else_promo) {
            int jmp_pc = comp_emit(c, IR_JMP, 0, 0, 0, 0);
            if (jmp_pc < 0) return;
            uint32_t else_start = c->inst_count;
            c->insts[jz_pc].imm = else_start;
            for (int i = 0; i < entry_sp; i++) {
                if (entry_stack[i].type == VTYPE_INT && join_types[i] == VTYPE_REAL) {
                    comp_emit(c, IR_CVR_I, entry_regs[i], entry_regs[i], 0, 0);
                }
            }
            c->insts[jmp_pc].imm = c->inst_count;
        } else {
            c->insts[jz_pc].imm = c->inst_count;
        }
        c->sp = entry_sp;
        for (int i = 0; i < entry_sp; i++) {
            c->stack[i] = make_reg(join_types[i], entry_regs[i]);
        }
        c->in_branch_depth--;
        return;
    }

    /* IFELSE: record patch point for end of THEN, compile ELSE, resolve join types & regs */
    uint32_t then_end_pc = c->inst_count;
    /* Reserve space: we'll emit a JMP after we know join types/regs — actually we don't know
     * else_stack types yet! So compile ELSE into the main buffer after a placeholder JMP,
     * and if THEN needed any promotions/moves, wait: we can emit THEN's moves by knowing
     * canonical join registers [0..out_sp-1] ONLY after seeing ELSE.
     * Cleaner: compile ELSE with a temporary buffer or emit THEN moves at a clean patch?
     * Even cleaner: compile THEN into a temporary instruction array, ELSE into a temporary
     * instruction array, reconcile types/regs, and append both cleanly! */
    /* Wait: THEN is already emitted at [jz_pc+1 .. then_end_pc). Let's capture ELSE cleanly
     * by saving insts[jz_pc+1 .. then_end_pc) first! */
    uint32_t then_body_start = (uint32_t)(jz_pc + 1);
    uint32_t then_body_len = then_end_pc - then_body_start;
    cove_ir_inst_t *then_saved = NULL;
    if (then_body_len > 0) {
        then_saved = (cove_ir_inst_t *)malloc(then_body_len * sizeof(cove_ir_inst_t));
        if (!then_saved) { c->err = 1; return; }
        memcpy(then_saved, c->insts + then_body_start, then_body_len * sizeof(cove_ir_inst_t));
    }
    /* Rewind inst_count to then_body_start to compile ELSE cleanly, wait — jump targets inside
     * then_saved are absolute PCs starting at then_body_start, which won't change when we put
     * then_saved right back at then_body_start! Only the suffix (then's moves) goes AFTER
     * then_body_start + then_body_len! So we DON'T need to rewind THEN at all — we just
     * splice ELSE after compiling ELSE into a temp compiler buffer, OR compile ELSE into a
     * sub-slice and shift its internal jump PCs! Shifting internal jump PCs is 5 lines of code! */
    free(then_saved);

    /* Compile ELSE starting at a temporary offset `else_tmp_start` */
    uint32_t else_tmp_start = c->inst_count;
    c->sp = entry_sp;
    memcpy(c->stack, entry_stack, (size_t)entry_sp * sizeof(sym_val_t));
    compile_block(c, else_pc, depth + 1);
    if (c->err) return;
    int else_sp = c->sp;
    if (else_sp != then_sp) { c->err = 1; return; }
    sym_val_t else_stack[100];
    memcpy(else_stack, c->stack, (size_t)else_sp * sizeof(sym_val_t));
    uint32_t else_body_len = c->inst_count - else_tmp_start;

    /* Copy ELSE body aside so we can emit THEN's type promotions + parallel moves + JMP first */
    cove_ir_inst_t *else_saved = NULL;
    if (else_body_len > 0) {
        else_saved = (cove_ir_inst_t *)malloc(else_body_len * sizeof(cove_ir_inst_t));
        if (!else_saved) { c->err = 1; return; }
        memcpy(else_saved, c->insts + else_tmp_start, else_body_len * sizeof(cove_ir_inst_t));
    }
    c->inst_count = else_tmp_start;

    /* Reconcile join types and choose clean join registers */
    vtype_t join_types[100];
    uint8_t join_regs[100];
    uint64_t join_busy = 0;
    for (int i = 0; i < then_sp; i++) {
        vtype_t t1 = then_stack[i].type;
        vtype_t t2 = else_stack[i].type;
        if (t1 == t2) join_types[i] = t1;
        else if ((t1 == VTYPE_INT && t2 == VTYPE_REAL) || (t1 == VTYPE_REAL && t2 == VTYPE_INT))
            join_types[i] = VTYPE_REAL;
        else { free(else_saved); c->err = 1; return; }

        if (i < entry_sp && !(join_busy & (1ULL << entry_regs[i]))) {
            join_regs[i] = entry_regs[i];
        } else {
            int r = 0;
            while (r < COVE_PS4_MAX_REGS && (join_busy & (1ULL << r))) r++;
            if (r >= COVE_PS4_MAX_REGS) { free(else_saved); c->err = 1; return; }
            join_regs[i] = (uint8_t)r;
        }
        join_busy |= (1ULL << join_regs[i]);
        if ((uint32_t)join_regs[i] + 1 > c->max_reg_used) c->max_reg_used = (uint32_t)join_regs[i] + 1;
    }

    /* Emit THEN epilogue (promotions + parallel moves + JMP to end) */
    uint64_t busy_t = join_busy;
    for (int i = 0; i < then_sp; i++)
        if (!then_stack[i].is_const) busy_t |= (1ULL << then_stack[i].reg);
    for (int i = 0; i < then_sp; i++) {
        if (then_stack[i].type != join_types[i]) {
            then_stack[i] = to_real(c, then_stack[i], busy_t);
            if (!then_stack[i].is_const) busy_t |= (1ULL << then_stack[i].reg);
        }
    }
    emit_parallel_assign(c, join_regs, then_stack, then_sp);
    int jmp_pc = comp_emit(c, IR_JMP, 0, 0, 0, 0);
    if (jmp_pc < 0) { free(else_saved); return; }

    /* Now place ELSE body and shift any internal JZ/JMP targets by delta */
    uint32_t else_final_start = c->inst_count;
    c->insts[jz_pc].imm = else_final_start;
    int32_t delta = (int32_t)else_final_start - (int32_t)else_tmp_start;
    for (uint32_t k = 0; k < else_body_len; k++) {
        cove_ir_inst_t ins = else_saved[k];
        if (ins.op == IR_JZ || ins.op == IR_JMP) {
            ins.imm = (uint32_t)((int32_t)ins.imm + delta);
        }
        comp_emit(c, ins.op, ins.dst, ins.src1, ins.src2, ins.imm);
    }
    free(else_saved);

    /* Emit ELSE epilogue (promotions + parallel moves) */
    uint64_t busy_e = join_busy;
    for (int i = 0; i < else_sp; i++)
        if (!else_stack[i].is_const) busy_e |= (1ULL << else_stack[i].reg);
    for (int i = 0; i < else_sp; i++) {
        if (else_stack[i].type != join_types[i]) {
            else_stack[i] = to_real(c, else_stack[i], busy_e);
            if (!else_stack[i].is_const) busy_e |= (1ULL << else_stack[i].reg);
        }
    }
    emit_parallel_assign(c, join_regs, else_stack, else_sp);
    c->insts[jmp_pc].imm = c->inst_count;

    c->sp = then_sp;
    for (int i = 0; i < then_sp; i++) {
        c->stack[i] = make_reg(join_types[i], join_regs[i]);
    }
    c->in_branch_depth--;
}

/* Helper: check if the next token in straight-line code starts a new cycle on top-of-stack */
static int is_cycle_start_tok(const cove_ps4_tok_t *tokens, size_t len, int pc) {
    if (pc < 0 || (size_t)pc >= len) return 0;
    cove_ps4_tok_t t = tokens[pc];
    if (t.type == COVE_PS_TOK_OPERATOR && t.u.op == COVE_PS_OP_DUP) return 1;
    if (t.type == COVE_PS_TOK_INT && (size_t)(pc + 1) < len &&
        tokens[pc + 1].type == COVE_PS_TOK_OPERATOR) {
        int op = tokens[pc + 1].u.op;
        if ((t.u.i == 0 && op == COVE_PS_OP_INDEX) ||
            (t.u.i == 1 && op == COVE_PS_OP_COPY))
            return 1;
    }
    return 0;
}

static void compile_block(compiler_t *c, int pc, int depth) {
    if (depth > 105) { c->err = 1; return; }
    while (!c->err && pc >= 0 && (size_t)pc < c->tok_count) {
        /* Straight-line segment boundary normalization:
         * When back at input stack depth m at top level, and registers have rotated
         * (not [r0..r(m-1)]), and next op starts a new expression (dup / 0 index / 1 copy),
         * canonicalize registers to [r0..r(m-1)] and record a segment mark! */
        if (c->in_branch_depth == 0 && c->sp == c->m && c->inst_count > 0 &&
            is_cycle_start_tok(c->tokens, c->tok_count, pc)) {
            int rotated = 0;
            for (int i = 0; i < c->m; i++) {
                if (c->stack[i].is_const || c->stack[i].reg != (uint8_t)i) { rotated = 1; break; }
            }
            if (rotated) {
                canonicalize_stack_regs(c);
                comp_record_seg_mark(c, c->inst_count);
            } else {
                comp_record_seg_mark(c, c->inst_count);
            }
        }

        cove_ps4_tok_t tok = c->tokens[pc++];
        if (tok.type == COVE_PS_TOK_INT) { sym_push(c, make_const_i(tok.u.i)); continue; }
        if (tok.type == COVE_PS_TOK_REAL) { sym_push(c, make_const_f(tok.u.f)); continue; }
        if (tok.type == COVE_PS_TOK_BOOL) { sym_push(c, make_const_b(tok.u.b)); continue; }
        if (tok.type != COVE_PS_TOK_OPERATOR) { c->err = 1; return; }

        switch (tok.u.op) {
        case COVE_PS_OP_RETURN:
            return;
        case COVE_PS_OP_TRUE:
            sym_push(c, make_const_b(1));
            break;
        case COVE_PS_OP_FALSE:
            sym_push(c, make_const_b(0));
            break;
        case COVE_PS_OP_POP: {
            sym_val_t dummy;
            sym_pop(c, &dummy);
            break;
        }
        case COVE_PS_OP_DUP:
            if (c->sp < 1) { c->err = 1; return; }
            sym_push(c, c->stack[c->sp - 1]);
            break;
        case COVE_PS_OP_EXCH:
            if (c->sp < 2) { c->err = 1; return; }
            { sym_val_t t = c->stack[c->sp - 1]; c->stack[c->sp - 1] = c->stack[c->sp - 2]; c->stack[c->sp - 2] = t; }
            break;
        case COVE_PS_OP_COPY: {
            sym_val_t nv;
            if (!sym_pop(c, &nv)) return;
            if (!nv.is_const) { c->err = 1; return; }
            int n = (nv.type == VTYPE_INT) ? (int32_t)nv.cval : ps_f2i(u2f(nv.cval));
            if (n < 0 || n > c->sp || c->sp + n >= 99) { c->err = 1; return; }
            for (int i = 0; i < n; i++) c->stack[c->sp + i] = c->stack[c->sp - n + i];
            c->sp += n;
            break;
        }
        case COVE_PS_OP_INDEX: {
            sym_val_t nv;
            if (!sym_pop(c, &nv)) return;
            if (!nv.is_const) { c->err = 1; return; }
            int n = (nv.type == VTYPE_INT) ? (int32_t)nv.cval : ps_f2i(u2f(nv.cval));
            if (n < 0 || n >= c->sp) { c->err = 1; return; }
            sym_push(c, c->stack[c->sp - 1 - n]);
            break;
        }
        case COVE_PS_OP_ROLL: {
            sym_val_t jv, nv;
            if (!sym_pop(c, &jv) || !sym_pop(c, &nv)) return;
            if (!jv.is_const || !nv.is_const) { c->err = 1; return; }
            int n = (nv.type == VTYPE_INT) ? (int32_t)nv.cval : ps_f2i(u2f(nv.cval));
            int j = (jv.type == VTYPE_INT) ? (int32_t)jv.cval : ps_f2i(u2f(jv.cval));
            if (n < 0 || n > c->sp) { c->err = 1; return; }
            if (n > 0 && j != 0) {
                j = (j >= 0) ? (j % n) : ((n - ((-j) % n)) % n);
                if (j != 0) {
                    sym_val_t tmp[100];
                    int base = c->sp - n;
                    for (int i = 0; i < n; i++) tmp[(i + j) % n] = c->stack[base + i];
                    memcpy(c->stack + base, tmp, (size_t)n * sizeof(sym_val_t));
                }
            }
            break;
        }
        case COVE_PS_OP_CVI: {
            sym_val_t a;
            if (!sym_pop(c, &a)) return;
            sym_push(c, to_int(c, a, 0));
            break;
        }
        case COVE_PS_OP_CVR: {
            sym_val_t a;
            if (!sym_pop(c, &a)) return;
            sym_push(c, to_real(c, a, 0));
            break;
        }
        case COVE_PS_OP_ABS: {
            sym_val_t a;
            if (!sym_pop(c, &a)) return;
            if (a.type == VTYPE_INT) {
                if (a.is_const) sym_push(c, make_const_i(ps_absi((int32_t)a.cval)));
                else {
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_ABS_I, (uint8_t)dst, a.reg, 0, 0);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                }
            } else {
                a = to_real(c, a, 0);
                if (a.is_const) sym_push(c, make_const_f(fabsf(u2f(a.cval))));
                else {
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_ABS_F, (uint8_t)dst, a.reg, 0, 0);
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                }
            }
            break;
        }
        case COVE_PS_OP_NEG: {
            sym_val_t a;
            if (!sym_pop(c, &a)) return;
            if (a.type == VTYPE_INT) {
                if (a.is_const) sym_push(c, make_const_i(ps_negi((int32_t)a.cval)));
                else if (c->inst_count > 0 &&
                         c->insts[c->inst_count - 1].op == IR_SUB_I &&
                         c->insts[c->inst_count - 1].dst == a.reg &&
                         reg_refcount_on_stack(c, a.reg) == 0) {
                    /* Peephole: -(b - a) == a - b (exact 32-bit int!) */
                    uint8_t s1 = c->insts[c->inst_count - 1].src1;
                    uint8_t s2 = c->insts[c->inst_count - 1].src2;
                    c->insts[c->inst_count - 1].src1 = s2;
                    c->insts[c->inst_count - 1].src2 = s1;
                    sym_push(c, a);
                } else {
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_NEG_I, (uint8_t)dst, a.reg, 0, 0);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                }
            } else {
                a = to_real(c, a, 0);
                if (a.is_const) sym_push(c, make_const_f(-u2f(a.cval)));
                else if (c->inst_count > 0 &&
                         c->insts[c->inst_count - 1].op == IR_SUB_F &&
                         c->insts[c->inst_count - 1].dst == a.reg &&
                         reg_refcount_on_stack(c, a.reg) == 0) {
                    /* Peephole: -(b - a) -> a - b (equal for finite results apart from the sign of zero) */
                    uint8_t s1 = c->insts[c->inst_count - 1].src1;
                    uint8_t s2 = c->insts[c->inst_count - 1].src2;
                    c->insts[c->inst_count - 1].src1 = s2;
                    c->insts[c->inst_count - 1].src2 = s1;
                    sym_push(c, a);
                } else {
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_NEG_F, (uint8_t)dst, a.reg, 0, 0);
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                }
            }
            break;
        }
        case COVE_PS_OP_ADD: {
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            if (a.type == VTYPE_INT && b.type == VTYPE_INT) {
                if (a.is_const && b.is_const) {
                    sym_push(c, make_const_i(ps_addi((int32_t)a.cval, (int32_t)b.cval)));
                } else if (a.is_const || b.is_const) {
                    sym_val_t rv = a.is_const ? b : a;
                    int32_t iv = (int32_t)(a.is_const ? a.cval : b.cval);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_ADD_I_IMM, (uint8_t)dst, rv.reg, 0, (uint32_t)iv);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                } else if (a.reg == b.reg) {
                    /* Canonicalize x + x -> x * 2 */
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_MUL_I_IMM, (uint8_t)dst, a.reg, 0, 2u);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                } else {
                    uint8_t s1 = a.reg < b.reg ? a.reg : b.reg;
                    uint8_t s2 = a.reg < b.reg ? b.reg : a.reg;
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_ADD_I, (uint8_t)dst, s1, s2, 0);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                }
            } else {
                uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
                a = to_real(c, a, bmask);
                uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
                b = to_real(c, b, amask);
                if (a.is_const && b.is_const) {
                    sym_push(c, make_const_f(u2f(a.cval) + u2f(b.cval)));
                } else if (a.is_const || b.is_const) {
                    sym_val_t rv = a.is_const ? b : a;
                    float fv = u2f(a.is_const ? a.cval : b.cval);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_ADD_F_IMM, (uint8_t)dst, rv.reg, 0, f2u(fv));
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                } else if (a.reg == b.reg) {
                    /* Canonicalize x + x -> x * 2.0f (bit-exact in IEEE-754) */
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_MUL_F_IMM, (uint8_t)dst, a.reg, 0, f2u(2.0f));
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                } else {
                    uint8_t s1 = a.reg < b.reg ? a.reg : b.reg;
                    uint8_t s2 = a.reg < b.reg ? b.reg : a.reg;
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_ADD_F, (uint8_t)dst, s1, s2, 0);
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                }
            }
            break;
        }
        case COVE_PS_OP_SUB: {
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            if (a.type == VTYPE_INT && b.type == VTYPE_INT) {
                if (a.is_const && b.is_const) {
                    sym_push(c, make_const_i(ps_subi((int32_t)a.cval, (int32_t)b.cval)));
                } else if (b.is_const) {
                    /* Canonicalize x - c -> x + (-c) (exact 32-bit modular int) */
                    int32_t negc = ps_negi((int32_t)b.cval);
                    if (negc == 0) sym_push(c, a);
                    else {
                        int dst = alloc_reg(c, 0);
                        comp_emit(c, IR_ADD_I_IMM, (uint8_t)dst, a.reg, 0, (uint32_t)negc);
                        sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                    }
                } else {
                    uint8_t ra = materialize(c, &a, 1ULL << b.reg);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_SUB_I, (uint8_t)dst, ra, b.reg, 0);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                }
            } else {
                uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
                a = to_real(c, a, bmask);
                uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
                b = to_real(c, b, amask);
                if (a.is_const && b.is_const) {
                    sym_push(c, make_const_f(u2f(a.cval) - u2f(b.cval)));
                } else if (b.is_const) {
                    /* Canonicalize x - c -> x + (-c) (exact bit-for-bit in IEEE-754 for finite c!) */
                    float negc = -u2f(b.cval);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_ADD_F_IMM, (uint8_t)dst, a.reg, 0, f2u(negc));
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                } else {
                    uint8_t ra = materialize(c, &a, 1ULL << b.reg);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_SUB_F, (uint8_t)dst, ra, b.reg, 0);
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                }
            }
            break;
        }
        case COVE_PS_OP_MUL: {
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            if (a.type == VTYPE_INT && b.type == VTYPE_INT) {
                if (a.is_const && b.is_const) {
                    sym_push(c, make_const_i(ps_muli((int32_t)a.cval, (int32_t)b.cval)));
                } else if (a.is_const || b.is_const) {
                    sym_val_t rv = a.is_const ? b : a;
                    int32_t iv = (int32_t)(a.is_const ? a.cval : b.cval);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_MUL_I_IMM, (uint8_t)dst, rv.reg, 0, (uint32_t)iv);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                } else {
                    uint8_t s1 = a.reg < b.reg ? a.reg : b.reg;
                    uint8_t s2 = a.reg < b.reg ? b.reg : a.reg;
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_MUL_I, (uint8_t)dst, s1, s2, 0);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                }
            } else {
                uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
                a = to_real(c, a, bmask);
                uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
                b = to_real(c, b, amask);
                if (a.is_const && b.is_const) {
                    sym_push(c, make_const_f(u2f(a.cval) * u2f(b.cval)));
                } else if (a.is_const || b.is_const) {
                    sym_val_t rv = a.is_const ? b : a;
                    float fv = u2f(a.is_const ? a.cval : b.cval);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_MUL_F_IMM, (uint8_t)dst, rv.reg, 0, f2u(fv));
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                } else {
                    uint8_t s1 = a.reg < b.reg ? a.reg : b.reg;
                    uint8_t s2 = a.reg < b.reg ? b.reg : a.reg;
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_MUL_F, (uint8_t)dst, s1, s2, 0);
                    sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
                }
            }
            break;
        }
        case COVE_PS_OP_DIV: {
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
            a = to_real(c, a, bmask);
            uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
            b = to_real(c, b, amask);
            if (a.is_const && b.is_const) {
                sym_push(c, make_const_f(ps_divf(u2f(a.cval), u2f(b.cval))));
            } else if (b.is_const) {
                int dst = alloc_reg(c, 0);
                comp_emit(c, IR_DIV_F_IMM, (uint8_t)dst, a.reg, 0, b.cval);
                sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
            } else {
                uint8_t ra = materialize(c, &a, 1ULL << b.reg);
                int dst = alloc_reg(c, 0);
                comp_emit(c, IR_DIV_F, (uint8_t)dst, ra, b.reg, 0);
                sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
            }
            break;
        }
        case COVE_PS_OP_IDIV: {
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
            a = to_int(c, a, bmask);
            uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
            b = to_int(c, b, amask);
            if (a.is_const && b.is_const) {
                sym_push(c, make_const_i(ps_idivi((int32_t)a.cval, (int32_t)b.cval)));
            } else {
                uint8_t ra = materialize(c, &a, !b.is_const ? (1ULL << b.reg) : 0ULL);
                uint8_t rb = materialize(c, &b, 1ULL << ra);
                int dst = alloc_reg(c, 0);
                comp_emit(c, IR_IDIV_I, (uint8_t)dst, ra, rb, 0);
                sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
            }
            break;
        }
        case COVE_PS_OP_MOD: {
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
            a = to_int(c, a, bmask);
            uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
            b = to_int(c, b, amask);
            if (a.is_const && b.is_const) {
                sym_push(c, make_const_i(ps_modi((int32_t)a.cval, (int32_t)b.cval)));
            } else if (b.is_const) {
                int dst = alloc_reg(c, 0);
                comp_emit(c, IR_MOD_I_IMM, (uint8_t)dst, a.reg, 0, b.cval);
                sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
            } else {
                uint8_t ra = materialize(c, &a, 1ULL << b.reg);
                int dst = alloc_reg(c, 0);
                comp_emit(c, IR_MOD_I, (uint8_t)dst, ra, b.reg, 0);
                sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
            }
            break;
        }
        case COVE_PS_OP_AND: {
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            if (a.type == VTYPE_INT && b.type == VTYPE_INT) {
                if (a.is_const && b.is_const) {
                    sym_push(c, make_const_i((int32_t)a.cval & (int32_t)b.cval));
                } else if (a.is_const || b.is_const) {
                    sym_val_t rv = a.is_const ? b : a;
                    uint32_t iv = a.is_const ? a.cval : b.cval;
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_AND_I_IMM, (uint8_t)dst, rv.reg, 0, iv);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                } else {
                    uint8_t s1 = a.reg < b.reg ? a.reg : b.reg;
                    uint8_t s2 = a.reg < b.reg ? b.reg : a.reg;
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_AND_I, (uint8_t)dst, s1, s2, 0);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                }
            } else if (a.type == VTYPE_BOOL && b.type == VTYPE_BOOL) {
                if (a.is_const && b.is_const) sym_push(c, make_const_b(a.cval && b.cval));
                else {
                    uint8_t ra = materialize(c, &a, !b.is_const ? (1ULL << b.reg) : 0ULL);
                    uint8_t rb = materialize(c, &b, 1ULL << ra);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_AND_B, (uint8_t)dst, ra, rb, 0);
                    sym_push(c, make_reg(VTYPE_BOOL, (uint8_t)dst));
                }
            } else { c->err = 1; return; }
            break;
        }
        case COVE_PS_OP_OR:
        case COVE_PS_OP_XOR: {
            int is_xor = (tok.u.op == COVE_PS_OP_XOR);
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            if (a.type == VTYPE_BOOL && b.type == VTYPE_BOOL) {
                if (a.is_const && b.is_const)
                    sym_push(c, make_const_b(is_xor ? (a.cval ^ b.cval) : (a.cval || b.cval)));
                else {
                    uint8_t ra = materialize(c, &a, !b.is_const ? (1ULL << b.reg) : 0ULL);
                    uint8_t rb = materialize(c, &b, 1ULL << ra);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, is_xor ? IR_XOR_B : IR_OR_B, (uint8_t)dst, ra, rb, 0);
                    sym_push(c, make_reg(VTYPE_BOOL, (uint8_t)dst));
                }
            } else {
                uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
                a = to_int(c, a, bmask);
                uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
                b = to_int(c, b, amask);
                if (a.is_const && b.is_const) {
                    int32_t r = is_xor ? ((int32_t)a.cval ^ (int32_t)b.cval) : ((int32_t)a.cval | (int32_t)b.cval);
                    sym_push(c, make_const_i(r));
                } else {
                    uint8_t ra = materialize(c, &a, !b.is_const ? (1ULL << b.reg) : 0ULL);
                    uint8_t rb = materialize(c, &b, 1ULL << ra);
                    uint8_t s1 = ra < rb ? ra : rb;
                    uint8_t s2 = ra < rb ? rb : ra;
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, is_xor ? IR_XOR_I : IR_OR_I, (uint8_t)dst, s1, s2, 0);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                }
            }
            break;
        }
        case COVE_PS_OP_NOT: {
            sym_val_t a;
            if (!sym_pop(c, &a)) return;
            if (a.type == VTYPE_BOOL) {
                if (a.is_const) { sym_push(c, make_const_b(!a.cval)); break; }
                /* Peephole: NOT(cmp) -> inverted cmp in place! (Exact because PS stack has no NaN) */
                if (c->inst_count > 0 && c->insts[c->inst_count - 1].dst == a.reg &&
                    reg_refcount_on_stack(c, a.reg) == 0) {
                    uint8_t prev = c->insts[c->inst_count - 1].op;
                    uint8_t inv = 0;
                    switch (prev) {
                    case IR_EQ_I: inv = IR_NE_I; break; case IR_NE_I: inv = IR_EQ_I; break;
                    case IR_LT_I: inv = IR_GE_I; break; case IR_GE_I: inv = IR_LT_I; break;
                    case IR_LE_I: inv = IR_GT_I; break; case IR_GT_I: inv = IR_LE_I; break;
                    case IR_LT_I_IMM: inv = IR_GE_I_IMM; break; case IR_GE_I_IMM: inv = IR_LT_I_IMM; break;
                    case IR_EQ_F: inv = IR_NE_F; break; case IR_NE_F: inv = IR_EQ_F; break;
                    case IR_LT_F: inv = IR_GE_F; break; case IR_GE_F: inv = IR_LT_F; break;
                    case IR_LE_F: inv = IR_GT_F; break; case IR_GT_F: inv = IR_LE_F; break;
                    case IR_LT_F_IMM: inv = IR_GE_F_IMM; break; case IR_GE_F_IMM: inv = IR_LT_F_IMM; break;
                    case IR_LE_F_IMM: inv = IR_GT_F_IMM; break; case IR_GT_F_IMM: inv = IR_LE_F_IMM; break;
                    default: break;
                    }
                    if (inv != 0) {
                        c->insts[c->inst_count - 1].op = inv;
                        sym_push(c, a);
                        break;
                    }
                }
                int dst = alloc_reg(c, 0);
                comp_emit(c, IR_NOT_B, (uint8_t)dst, a.reg, 0, 0);
                sym_push(c, make_reg(VTYPE_BOOL, (uint8_t)dst));
            } else {
                a = to_int(c, a, 0);
                if (a.is_const) sym_push(c, make_const_i(~(int32_t)a.cval));
                else {
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, IR_NOT_I, (uint8_t)dst, a.reg, 0, 0);
                    sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
                }
            }
            break;
        }
        case COVE_PS_OP_BITSHIFT: {
            sym_val_t s, a;
            if (!sym_pop(c, &s) || !sym_pop(c, &a)) return;
            uint64_t smask = (!s.is_const ? (1ULL << s.reg) : 0ULL);
            a = to_int(c, a, smask);
            uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
            s = to_int(c, s, amask);
            if (a.is_const && s.is_const) {
                sym_push(c, make_const_i(ps_bitshifti((int32_t)a.cval, (int32_t)s.cval)));
            } else {
                uint8_t ra = materialize(c, &a, !s.is_const ? (1ULL << s.reg) : 0ULL);
                uint8_t rs = materialize(c, &s, 1ULL << ra);
                int dst = alloc_reg(c, 0);
                comp_emit(c, IR_BITSHIFT_I, (uint8_t)dst, ra, rs, 0);
                sym_push(c, make_reg(VTYPE_INT, (uint8_t)dst));
            }
            break;
        }
        case COVE_PS_OP_CEILING:
        case COVE_PS_OP_FLOOR:
        case COVE_PS_OP_SQRT:
        case COVE_PS_OP_LN:
        case COVE_PS_OP_LOG:
        case COVE_PS_OP_SIN:
        case COVE_PS_OP_COS: {
            sym_val_t a;
            if (!sym_pop(c, &a)) return;
            a = to_real(c, a, 0);
            if (a.is_const) {
                float x = u2f(a.cval), r = 0.0f;
                switch (tok.u.op) {
                case COVE_PS_OP_CEILING: r = ceilf(x); break;
                case COVE_PS_OP_FLOOR:   r = floorf(x); break;
                case COVE_PS_OP_SQRT:    r = sqrtf(x); break;
                case COVE_PS_OP_LN:      r = logf(x); break;
                case COVE_PS_OP_LOG:     r = log10f(x); break;
                case COVE_PS_OP_SIN:     r = sinf(x / COVE_FZ_RADIAN); break;
                case COVE_PS_OP_COS:     r = cosf(x / COVE_FZ_RADIAN); break;
                }
                sym_push(c, make_const_f(r));
            } else {
                uint8_t irop = IR_NOP;
                switch (tok.u.op) {
                case COVE_PS_OP_CEILING: irop = IR_CEIL_F; break;
                case COVE_PS_OP_FLOOR:   irop = IR_FLOOR_F; break;
                case COVE_PS_OP_SQRT:    irop = IR_SQRT_F; break;
                case COVE_PS_OP_LN:      irop = IR_LN_F; break;
                case COVE_PS_OP_LOG:     irop = IR_LOG_F; break;
                case COVE_PS_OP_SIN:     irop = IR_SIN_F; break;
                case COVE_PS_OP_COS:     irop = IR_COS_F; break;
                }
                int dst = alloc_reg(c, 0);
                comp_emit(c, irop, (uint8_t)dst, a.reg, 0, 0);
                sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
            }
            break;
        }
        case COVE_PS_OP_ROUND:
        case COVE_PS_OP_TRUNCATE: {
            sym_val_t a;
            if (!sym_pop(c, &a)) return;
            if (a.type == VTYPE_INT) { sym_push(c, a); break; }
            a = to_real(c, a, 0);
            if (a.is_const) {
                float x = u2f(a.cval);
                sym_push(c, make_const_f(tok.u.op == COVE_PS_OP_ROUND ? ps_roundf(x) : ps_truncf(x)));
            } else {
                int dst = alloc_reg(c, 0);
                comp_emit(c, tok.u.op == COVE_PS_OP_ROUND ? IR_ROUND_F : IR_TRUNC_F, (uint8_t)dst, a.reg, 0, 0);
                sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
            }
            break;
        }
        case COVE_PS_OP_EXP:
        case COVE_PS_OP_ATAN: {
            int is_atan = (tok.u.op == COVE_PS_OP_ATAN);
            if (is_atan) c->has_atan = 1;
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
            a = to_real(c, a, bmask);
            uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
            b = to_real(c, b, amask);
            if (a.is_const && b.is_const) {
                float r = is_atan ? ps_atanf(u2f(a.cval), u2f(b.cval)) : ps_expf(u2f(a.cval), u2f(b.cval));
                sym_push(c, make_const_f(r));
            } else {
                uint8_t ra = materialize(c, &a, !b.is_const ? (1ULL << b.reg) : 0ULL);
                uint8_t rb = materialize(c, &b, 1ULL << ra);
                int dst = alloc_reg(c, 0);
                comp_emit(c, is_atan ? IR_ATAN_F : IR_EXP_F, (uint8_t)dst, ra, rb, 0);
                sym_push(c, make_reg(VTYPE_REAL, (uint8_t)dst));
            }
            break;
        }
        case COVE_PS_OP_EQ:
        case COVE_PS_OP_NE:
        case COVE_PS_OP_LT:
        case COVE_PS_OP_LE:
        case COVE_PS_OP_GT:
        case COVE_PS_OP_GE: {
            sym_val_t b, a;
            if (!sym_pop(c, &b) || !sym_pop(c, &a)) return;
            int op = tok.u.op;
            if ((op == COVE_PS_OP_EQ || op == COVE_PS_OP_NE) && a.type == VTYPE_BOOL && b.type == VTYPE_BOOL) {
                if (a.is_const && b.is_const) {
                    sym_push(c, make_const_b(op == COVE_PS_OP_EQ ? (a.cval == b.cval) : (a.cval != b.cval)));
                } else {
                    uint8_t ra = materialize(c, &a, !b.is_const ? (1ULL << b.reg) : 0ULL);
                    uint8_t rb = materialize(c, &b, 1ULL << ra);
                    int dst = alloc_reg(c, 0);
                    comp_emit(c, op == COVE_PS_OP_EQ ? IR_EQ_I : IR_NE_I, (uint8_t)dst, ra, rb, 0);
                    sym_push(c, make_reg(VTYPE_BOOL, (uint8_t)dst));
                }
                break;
            }
            if (a.type == VTYPE_INT && b.type == VTYPE_INT) {
                if (a.is_const && b.is_const) {
                    int32_t ia = (int32_t)a.cval, ib = (int32_t)b.cval, res = 0;
                    if (op == COVE_PS_OP_EQ) res = (ia == ib);
                    else if (op == COVE_PS_OP_NE) res = (ia != ib);
                    else if (op == COVE_PS_OP_LT) res = (ia < ib);
                    else if (op == COVE_PS_OP_LE) res = (ia <= ib);
                    else if (op == COVE_PS_OP_GT) res = (ia > ib);
                    else res = (ia >= ib);
                    sym_push(c, make_const_b(res));
                } else {
                    /* Flip const-on-left to canonical reg-on-left */
                    if (a.is_const && !b.is_const) {
                        sym_val_t t = a; a = b; b = t;
                        if (op == COVE_PS_OP_LT) op = COVE_PS_OP_GT;
                        else if (op == COVE_PS_OP_GT) op = COVE_PS_OP_LT;
                        else if (op == COVE_PS_OP_LE) op = COVE_PS_OP_GE;
                        else if (op == COVE_PS_OP_GE) op = COVE_PS_OP_LE;
                    }
                    if (b.is_const && (op == COVE_PS_OP_LT || op == COVE_PS_OP_GE)) {
                        int dst = alloc_reg(c, 0);
                        comp_emit(c, op == COVE_PS_OP_LT ? IR_LT_I_IMM : IR_GE_I_IMM, (uint8_t)dst, a.reg, 0, b.cval);
                        sym_push(c, make_reg(VTYPE_BOOL, (uint8_t)dst));
                    } else {
                        uint8_t ra = materialize(c, &a, !b.is_const ? (1ULL << b.reg) : 0ULL);
                        uint8_t rb = materialize(c, &b, 1ULL << ra);
                        uint8_t irop = (op == COVE_PS_OP_EQ) ? IR_EQ_I : (op == COVE_PS_OP_NE) ? IR_NE_I :
                                       (op == COVE_PS_OP_LT) ? IR_LT_I : (op == COVE_PS_OP_LE) ? IR_LE_I :
                                       (op == COVE_PS_OP_GT) ? IR_GT_I : IR_GE_I;
                        int dst = alloc_reg(c, 0);
                        comp_emit(c, irop, (uint8_t)dst, ra, rb, 0);
                        sym_push(c, make_reg(VTYPE_BOOL, (uint8_t)dst));
                    }
                }
            } else {
                uint64_t bmask = (!b.is_const ? (1ULL << b.reg) : 0ULL);
                a = to_real(c, a, bmask);
                uint64_t amask = (!a.is_const ? (1ULL << a.reg) : 0ULL);
                b = to_real(c, b, amask);
                if (a.is_const && b.is_const) {
                    float fa = u2f(a.cval), fb = u2f(b.cval);
                    int res = 0;
                    if (op == COVE_PS_OP_EQ) res = (fa == fb);
                    else if (op == COVE_PS_OP_NE) res = (fa != fb);
                    else if (op == COVE_PS_OP_LT) res = (fa < fb);
                    else if (op == COVE_PS_OP_LE) res = (fa <= fb);
                    else if (op == COVE_PS_OP_GT) res = (fa > fb);
                    else res = (fa >= fb);
                    sym_push(c, make_const_b(res));
                } else {
                    if (a.is_const && !b.is_const) {
                        sym_val_t t = a; a = b; b = t;
                        if (op == COVE_PS_OP_LT) op = COVE_PS_OP_GT;
                        else if (op == COVE_PS_OP_GT) op = COVE_PS_OP_LT;
                        else if (op == COVE_PS_OP_LE) op = COVE_PS_OP_GE;
                        else if (op == COVE_PS_OP_GE) op = COVE_PS_OP_LE;
                    }
                    if (b.is_const && (op == COVE_PS_OP_LT || op == COVE_PS_OP_LE ||
                                       op == COVE_PS_OP_GT || op == COVE_PS_OP_GE)) {
                        uint8_t irop = (op == COVE_PS_OP_LT) ? IR_LT_F_IMM : (op == COVE_PS_OP_LE) ? IR_LE_F_IMM :
                                       (op == COVE_PS_OP_GT) ? IR_GT_F_IMM : IR_GE_F_IMM;
                        int dst = alloc_reg(c, 0);
                        comp_emit(c, irop, (uint8_t)dst, a.reg, 0, b.cval);
                        sym_push(c, make_reg(VTYPE_BOOL, (uint8_t)dst));
                    } else {
                        uint8_t ra = materialize(c, &a, !b.is_const ? (1ULL << b.reg) : 0ULL);
                        uint8_t rb = materialize(c, &b, 1ULL << ra);
                        uint8_t irop = (op == COVE_PS_OP_EQ) ? IR_EQ_F : (op == COVE_PS_OP_NE) ? IR_NE_F :
                                       (op == COVE_PS_OP_LT) ? IR_LT_F : (op == COVE_PS_OP_LE) ? IR_LE_F :
                                       (op == COVE_PS_OP_GT) ? IR_GT_F : IR_GE_F;
                        int dst = alloc_reg(c, 0);
                        comp_emit(c, irop, (uint8_t)dst, ra, rb, 0);
                        sym_push(c, make_reg(VTYPE_BOOL, (uint8_t)dst));
                    }
                }
            }
            break;
        }
        case COVE_PS_OP_IF: {
            if ((size_t)(pc + 2) >= c->tok_count) { c->err = 1; return; }
            int then_pc = c->tokens[pc + 1].u.block;
            int next_pc = c->tokens[pc + 2].u.block;
            compile_if_or_ifelse(c, 0, then_pc, -1, depth);
            pc = next_pc;
            break;
        }
        case COVE_PS_OP_IFELSE: {
            if ((size_t)(pc + 2) >= c->tok_count) { c->err = 1; return; }
            int else_pc = c->tokens[pc + 0].u.block;
            int then_pc = c->tokens[pc + 1].u.block;
            int next_pc = c->tokens[pc + 2].u.block;
            compile_if_or_ifelse(c, 1, then_pc, else_pc, depth);
            pc = next_pc;
            break;
        }
        default:
            c->err = 1;
            return;
        }
    }
}

/* ============================================================================
 * 5. General Exact Loop Rolling + Exact-Bit Cycle Analysis + Param-Loop Folding
 * ============================================================================ */

static int inst_has_imm_param(uint8_t op) {
    return op == IR_LOAD_IMM || op == IR_ADD_I_IMM || op == IR_MUL_I_IMM ||
           op == IR_MOD_I_IMM || op == IR_AND_I_IMM || op == IR_ADD_F_IMM ||
           op == IR_SUB_F_IMM || op == IR_MUL_F_IMM || op == IR_DIV_F_IMM ||
           op == IR_LT_I_IMM || op == IR_GE_I_IMM || op == IR_LT_F_IMM ||
           op == IR_LE_F_IMM || op == IR_GT_F_IMM || op == IR_GE_F_IMM;
}

static void inst_rw_masks(const cove_ir_inst_t *ins, uint64_t *rmask, uint64_t *wmask) {
    *rmask = 0;
    *wmask = 0;
    uint8_t op = ins->op;
    if (op == IR_NOP || op == IR_RET || op == IR_JMP || op == IR_LOOP_BEGIN ||
        op == IR_LOOP_END || op == IR_PARAM_LOOP)
        return;
    if (op == IR_JZ) {
        *rmask = 1ULL << ins->src1;
        return;
    }
    *wmask = 1ULL << ins->dst;
    if (op == IR_LOAD_IMM || op == IR_LOAD_PARAM) return;
    /* Unary ops */
    if (op == IR_MOV || op == IR_CVI_F || op == IR_CVR_I ||
        op == IR_ADD_I_IMM || op == IR_MUL_I_IMM || op == IR_MOD_I_IMM || op == IR_AND_I_IMM ||
        op == IR_NEG_I || op == IR_ABS_I || op == IR_NOT_I ||
        op == IR_ADD_F_IMM || op == IR_SUB_F_IMM || op == IR_MUL_F_IMM || op == IR_DIV_F_IMM ||
        op == IR_NEG_F || op == IR_ABS_F || op == IR_CEIL_F || op == IR_FLOOR_F ||
        op == IR_ROUND_F || op == IR_TRUNC_F || op == IR_SQRT_F || op == IR_LN_F ||
        op == IR_LOG_F || op == IR_SIN_F || op == IR_COS_F ||
        op == IR_LT_I_IMM || op == IR_GE_I_IMM ||
        op == IR_LT_F_IMM || op == IR_LE_F_IMM || op == IR_GT_F_IMM || op == IR_GE_F_IMM ||
        op == IR_NOT_B) {
        *rmask = 1ULL << ins->src1;
        return;
    }
    /* Binary ops */
    *rmask = (1ULL << ins->src1) | (1ULL << ins->src2);
}

void cove_ps4_inst_masks(const cove_ir_inst_t *ins, uint64_t *reads, uint64_t *writes) {
    inst_rw_masks(ins, reads, writes);
}

/* Check if a rolled loop body [0..L-1] qualifies for exact-bit Brent cycle acceleration. */
static int analyze_loop_cycle_accel(const cove_ir_inst_t *body, uint32_t L, uint32_t count, cove_loop_meta_t *out) {
    if (count < 16 || L == 0 || L > 128) return 0;
    /* Backward liveness on structured forward-only DAG (no backward jumps inside body) */
    uint64_t live_in = 0;
    uint64_t any_write = 0;
    uint64_t must_def = 0;
    for (uint32_t i = 0; i < L; i++) {
        uint8_t op = body[i].op;
        if (op == IR_LOOP_BEGIN || op == IR_LOOP_END || op == IR_PARAM_LOOP || op == IR_RET)
            return 0;
        if ((op == IR_JZ || op == IR_JMP) && body[i].imm <= i)
            return 0; /* Only forward jumps inside body */
    }

    /* Conservative dataflow: compute live_in by stepping backwards; at conditional jumps,
     * union live sets across taken & fallthrough paths. */
    uint64_t live_before[130];
    live_before[L] = 0; /* Wait: loop-carried regs are live-out too! Compute fixed point (2 passes). */
    for (uint32_t i = 0; i <= L; i++) live_before[i] = 0;
    for (int iter = 0; iter < 3; iter++) {
        uint64_t exit_live = live_before[0];
        live_before[L] = exit_live;
        for (int i = (int)L - 1; i >= 0; i--) {
            const cove_ir_inst_t *ins = &body[i];
            uint64_t rm, wm;
            inst_rw_masks(ins, &rm, &wm);
            uint64_t out_l = live_before[i + 1];
            if (ins->op == IR_JMP) {
                uint32_t t = ins->imm;
                out_l = (t <= L) ? live_before[t] : exit_live;
            } else if (ins->op == IR_JZ) {
                uint32_t t = ins->imm;
                out_l |= (t <= L) ? live_before[t] : exit_live;
            }
            live_before[i] = (out_l & ~wm) | rm;
        }
    }
    live_in = live_before[0];
    for (uint32_t i = 0; i < L; i++) {
        uint64_t rm, wm;
        inst_rw_masks(&body[i], &rm, &wm);
        any_write |= wm;
    }
    (void)must_def;

    uint64_t carried = live_in & any_write;
    if (carried == 0) return 0;

    /* Identify at most one pure additive int32 counter among carried registers:
     * A register `cr` is a pure counter iff EVERY read of `cr` in body is ONLY:
     *   (a) IR_ADD_I_IMM(dst=cr, src1=cr, imm=k), OR
     *   (b) IR_ADD_I_IMM(dst=t, src1=cr, imm=k) followed only by IR_MOV(dst=cr, src1=t)
     *       where `t` is never read by anything else! */
    int counter_reg = -1;
    for (int r = 0; r < COVE_PS4_MAX_REGS; r++) {
        if (!(carried & (1ULL << r))) continue;
        int valid = 1;
        int saw_add = 0;
        for (uint32_t i = 0; i < L; i++) {
            const cove_ir_inst_t *ins = &body[i];
            uint64_t rm, wm;
            inst_rw_masks(ins, &rm, &wm);
            if (rm & (1ULL << r)) {
                if (ins->op == IR_ADD_I_IMM && ins->src1 == r && ins->dst == r) {
                    saw_add = 1;
                } else if (ins->op == IR_ADD_I_IMM && ins->src1 == r && ins->dst != r) {
                    /* Check that dst `t` is ONLY copied back to `r` and never read elsewhere */
                    uint8_t t = ins->dst;
                    int t_ok = 0;
                    for (uint32_t j = i + 1; j < L; j++) {
                        uint64_t rm2, wm2;
                        inst_rw_masks(&body[j], &rm2, &wm2);
                        if (rm2 & (1ULL << t)) {
                            if (body[j].op == IR_MOV && body[j].src1 == t && body[j].dst == r) {
                                t_ok = 1;
                            } else {
                                valid = 0;
                                break;
                            }
                        }
                        if (wm2 & (1ULL << t)) break;
                    }
                    if (!t_ok) valid = 0;
                    else saw_add = 1;
                } else {
                    valid = 0;
                }
            }
            if (!valid) break;
        }
        /* Also ensure every write to `r` is either that add or the mov from that add */
        if (valid && saw_add) {
            for (uint32_t i = 0; i < L; i++) {
                const cove_ir_inst_t *ins = &body[i];
                uint64_t rm, wm;
                inst_rw_masks(ins, &rm, &wm);
                if (wm & (1ULL << r)) {
                    if (ins->op == IR_ADD_I_IMM && ins->src1 == r) continue;
                    if (ins->op == IR_MOV) {
                        /* Verify src1 came from IR_ADD_I_IMM(r, k) */
                        uint8_t t = ins->src1;
                        int found = 0;
                        for (int j = (int)i - 1; j >= 0; j--) {
                            uint64_t rm2, wm2;
                            inst_rw_masks(&body[j], &rm2, &wm2);
                            if (wm2 & (1ULL << t)) {
                                if (body[j].op == IR_ADD_I_IMM && body[j].src1 == r) found = 1;
                                break;
                            }
                        }
                        if (found) continue;
                    }
                    valid = 0;
                    break;
                }
            }
        }
        if (valid && saw_add) {
            counter_reg = r;
            break;
        }
    }

    uint64_t state_mask = carried;
    if (counter_reg >= 0) state_mask &= ~(1ULL << counter_reg);
    uint32_t ns = 0;
    memset(out, 0, sizeof(*out));
    for (int r = 0; r < COVE_PS4_MAX_REGS; r++) {
        if (state_mask & (1ULL << r)) {
            if (ns >= COVE_PS4_MAX_STATE_REGS) return 0;
            out->state_regs[ns++] = (uint8_t)r;
        }
    }
    if (ns == 0) return 0;
    out->num_state_regs = ns;
    if (counter_reg >= 0) {
        out->has_counter = 1;
        out->counter_reg = (uint8_t)counter_reg;
        out->counter_is_float = 0;
    }
    return 1;
}

/* Compare two blocks [a..a+L) and [b..b+L) for exact equivalence (relative jumps!). */
static int blocks_equal_exact(const cove_ir_inst_t *insts, uint32_t a, uint32_t b, uint32_t L, size_t *budget) {
    for (uint32_t i = 0; i < L; i++) {
        if (!*budget) return 0;
        --*budget;
        const cove_ir_inst_t *ia = &insts[a + i];
        const cove_ir_inst_t *ib = &insts[b + i];
        if (ia->op != ib->op || ia->dst != ib->dst || ia->src1 != ib->src1 || ia->src2 != ib->src2)
            return 0;
        if (ia->op == IR_JZ || ia->op == IR_JMP) {
            /* Jump target must be internal to block [a..a+L] and have matching relative offset */
            if (ia->imm < a || ia->imm > a + L || ib->imm < b || ib->imm > b + L)
                return 0;
            if ((ia->imm - a) != (ib->imm - b))
                return 0;
        } else if (ia->imm != ib->imm) {
            return 0;
        }
    }
    return 1;
}

static uint32_t count_jump_targets_inside(const cove_ir_inst_t *insts, uint32_t n, uint32_t start, uint32_t end) {
    /* Verify no jump from outside [start, end) targets strictly inside (start, end) */
    for (uint32_t i = 0; i < n; i++) {
        if (i >= start && i < end) continue;
        if (insts[i].op == IR_JZ || insts[i].op == IR_JMP) {
            if (insts[i].imm > start && insts[i].imm < end) return 1;
        }
    }
    return 0;
}

static int roll_identical_loops(
    cove_ir_inst_t   **io_insts,
    uint32_t          *io_count,
    cove_loop_meta_t **out_metas,
    uint32_t          *out_meta_count,
    uint32_t          *io_seg_marks,
    uint32_t          *io_seg_mark_count)
{
    cove_ir_inst_t *in = *io_insts;
    uint32_t n = *io_count;
    if (n < 16) return 1;
    /* Rejected runs can overlap. Bound repeated comparisons and jump scans. */
    size_t budget = (size_t)n * 64 + 4096;
    /* Fast skip: if a huge straight-line program has thousands of distinct segment marks
     * (parameterized table loop like Feistel), let roll_param_loops handle it in O(N)! */
    if (n > 50000u && io_seg_mark_count && *io_seg_mark_count > 1000u) {
        /* Quick probe: check if the first 2 segments are bit-identical; if not, skip O(N*96) scan */
        uint32_t a0 = io_seg_marks[0], a1 = io_seg_marks[1], a2 = io_seg_marks[2];
        if (a1 > a0 && a2 > a1 && (a1 - a0) == (a2 - a1) && !blocks_equal_exact(in, a0, a1, a1 - a0, &budget)) {
            *out_metas = NULL;
            *out_meta_count = 0;
            return 1;
        }
    }

    /* Precompute jump-in target bitmap so we never roll across an external jump target */
    uint8_t *is_jtarget = (uint8_t *)calloc(n + 1, 1);
    if (!is_jtarget) return 0;
    for (uint32_t i = 0; i < n; i++) {
        if ((in[i].op == IR_JZ || in[i].op == IR_JMP) && in[i].imm <= n)
            is_jtarget[in[i].imm] = 1;
    }

    cove_ir_inst_t *out = (cove_ir_inst_t *)malloc((size_t)(n + 64) * sizeof(cove_ir_inst_t));
    uint32_t *pc_map = (uint32_t *)malloc((size_t)(n + 1) * sizeof(uint32_t));
    cove_loop_meta_t *metas = NULL;
    uint32_t meta_count = 0, meta_cap = 0;
    if (!out || !pc_map) { free(is_jtarget); free(out); free(pc_map); return 0; }

    uint32_t out_n = 0;
    uint32_t i = 0;
    while (i < n) {
        uint32_t best_L = 0, best_K = 0;
        /* Fast search for repeating block starting at i: look for next occurrence of in[i]
         * within [i+2 .. min(n, i+96)]. */
        uint32_t max_L = n - i;
        if (max_L > 96) max_L = 96;
        for (uint32_t L = 2; budget && L <= max_L && i + 4 * L <= n; L++) {
            /* Quick filter on first instruction opcode/regs */
            if (in[i + L].op != in[i].op || in[i + L].dst != in[i].dst ||
                in[i + L].src1 != in[i].src1 || in[i + L].src2 != in[i].src2)
                continue;
            /* Check if all jumps inside [i..i+L) stay inside [i..i+L] */
            int closed = 1;
            for (uint32_t k = 0; k < L; k++) {
                uint8_t op = in[i + k].op;
                if (op == IR_RET || op == IR_LOOP_BEGIN || op == IR_LOOP_END || op == IR_PARAM_LOOP) {
                    closed = 0; break;
                }
                if (op == IR_JZ || op == IR_JMP) {
                    if (in[i + k].imm < i || in[i + k].imm > i + L) { closed = 0; break; }
                }
            }
            if (!closed) continue;
            if (!blocks_equal_exact(in, i, i + L, L, &budget)) continue;
            uint32_t K = 2;
            while (i + (K + 1) * L <= n && blocks_equal_exact(in, i, i + K * L, L, &budget)) {
                K++;
            }
            if (K >= 4 && K * L > best_K * best_L) {
                /* Verify no external jump lands inside the rolled range */
                int ext_hit = 0;
                for (uint32_t p = i + 1; p < i + K * L; p++) {
                    if (!budget) break;
                    budget--;
                    if (is_jtarget[p]) {
                        /* Reserve the whole external scan, even if it exits early. */
                        if (budget < n) { budget = 0; break; }
                        budget -= n;
                        /* Only OK if targeted solely by internal block jumps */
                        if (count_jump_targets_inside(in, n, i, i + K * L)) { ext_hit = 1; break; }
                        else break; /* Already checked whole range */
                    }
                }
                if (budget && !ext_hit) {
                    best_L = L;
                    best_K = K;
                    break; /* Shortest period L gives maximal rolling */
                }
            }
        }

        if (best_K >= 4) {
            /* Build rebased body for cycle analysis (0-based relative jump targets) */
            cove_ir_inst_t body[128];
            for (uint32_t k = 0; k < best_L; k++) {
                body[k] = in[i + k];
                if (body[k].op == IR_JZ || body[k].op == IR_JMP)
                    body[k].imm -= i;
            }
            cove_loop_meta_t meta;
            uint8_t meta_idx = 0xFF;
            if (analyze_loop_cycle_accel(body, best_L, best_K, &meta) && meta_count < 250) {
                if (meta_count >= meta_cap) {
                    meta_cap = meta_cap ? meta_cap * 2 : 8;
                    cove_loop_meta_t *grown = realloc(metas, meta_cap * sizeof(*metas));
                    if (!grown) { free(metas); free(is_jtarget); free(out); free(pc_map); return 0; }
                    metas = grown;
                }
                meta_idx = (uint8_t)meta_count;
                metas[meta_count++] = meta;
            }

            uint32_t begin_pc = out_n;
            for (uint32_t p = i; p < i + best_K * best_L; p++) pc_map[p] = begin_pc;
            out[out_n++] = (cove_ir_inst_t){ IR_LOOP_BEGIN, meta_idx, 0, 0, best_K };
            uint32_t body_start = out_n;
            for (uint32_t k = 0; k < best_L; k++) {
                cove_ir_inst_t ins = body[k];
                if (ins.op == IR_JZ || ins.op == IR_JMP)
                    ins.imm += body_start;
                out[out_n++] = ins;
            }
            out[out_n++] = (cove_ir_inst_t){ IR_LOOP_END, meta_idx, 0, 0, begin_pc };
            i += best_K * best_L;
        } else {
            pc_map[i] = out_n;
            out[out_n++] = in[i++];
        }
    }
    pc_map[n] = out_n;

    /* Remap jumps outside rolled loops */
    int in_loop = 0;
    for (uint32_t k = 0; k < out_n; k++) {
        if (out[k].op == IR_LOOP_BEGIN) { in_loop++; continue; }
        if (out[k].op == IR_LOOP_END) { in_loop--; continue; }
        if (in_loop == 0 && (out[k].op == IR_JZ || out[k].op == IR_JMP)) {
            if (out[k].imm <= n) out[k].imm = pc_map[out[k].imm];
        }
    }
    /* Remap seg_marks if no loops were rolled or adjust them */
    if (io_seg_marks && io_seg_mark_count) {
        uint32_t w = 0;
        for (uint32_t k = 0; k < *io_seg_mark_count; k++) {
            uint32_t mpc = pc_map[io_seg_marks[k]];
            if (w == 0 || io_seg_marks[w - 1] != mpc) io_seg_marks[w++] = mpc;
        }
        *io_seg_mark_count = w;
    }

    free(is_jtarget);
    free(pc_map);
    free(in);
    *io_insts = out;
    *io_count = out_n;
    *out_metas = metas;
    *out_meta_count = meta_count;
    return 1;
}

/* Structural comparison of two straight-line segments [a..a+L) and [b..b+L), ignoring
 * varying additive/multiplicative constants while preserving constant modulo/bitmask divisors
 * so constant-division specialization (mulhi / bitmask) stays 100% intact! */
static int segs_struct_equal(const cove_ir_inst_t *insts, uint32_t a, uint32_t b, uint32_t L) {
    for (uint32_t i = 0; i < L; i++) {
        const cove_ir_inst_t *ia = &insts[a + i];
        const cove_ir_inst_t *ib = &insts[b + i];
        if (ia->op != ib->op || ia->dst != ib->dst || ia->src1 != ib->src1 || ia->src2 != ib->src2)
            return 0;
        if (ia->op == IR_MOD_I_IMM || ia->op == IR_AND_I_IMM) {
            if (ia->imm != ib->imm) return 0;
        } else if (!inst_has_imm_param(ia->op) && ia->imm != ib->imm) {
            return 0;
        }
    }
    return 1;
}

static int roll_param_loops(
    cove_ir_inst_t          **io_insts,
    uint32_t                 *io_count,
    const uint32_t           *seg_marks,
    uint32_t                  seg_mark_count,
    cove_param_loop_meta_t  **out_ploops,
    uint32_t                 *out_ploop_count,
    cove_param_step_t       **out_psteps,
    uint32_t                 *out_pstep_count)
{
    *out_ploops = NULL;
    *out_ploop_count = 0;
    *out_psteps = NULL;
    *out_pstep_count = 0;

    if (!seg_marks || seg_mark_count < 20) return 1;

    cove_ir_inst_t *in = *io_insts;
    uint32_t n = *io_count;

    /* Find longest contiguous run of straight-line segments (marked by seg_marks) that all
     * fit in <= COVE_PS4_MAX_TEMPLATES templates, each with <= 3 immediate params and length <= 32. */
    typedef struct {
        uint32_t start;
        uint32_t len;
        uint32_t param_count;
        uint32_t param_pos[3];
    } tmpl_info_t;

    uint32_t best_s0 = 0, best_s1 = 0;
    uint32_t s = 0;
    while (s + 1 < seg_mark_count) {
        tmpl_info_t tmpls[COVE_PS4_MAX_TEMPLATES];
        uint32_t n_tmpls = 0;
        uint32_t cur = s;
        while (cur + 1 < seg_mark_count) {
            uint32_t a = seg_marks[cur], b = seg_marks[cur + 1];
            if (b <= a || b - a > 32) break;
            uint32_t L = b - a;
            int ok = 1;
            uint32_t pcnt = 0;
            uint32_t ppos[3] = {0, 0, 0};
            for (uint32_t k = 0; k < L; k++) {
                uint8_t op = in[a + k].op;
                if (op == IR_JZ || op == IR_JMP || op == IR_RET ||
                    op == IR_LOOP_BEGIN || op == IR_LOOP_END || op == IR_PARAM_LOOP) {
                    ok = 0; break;
                }
                if (inst_has_imm_param(op)) {
                    if (pcnt >= 3) { ok = 0; break; }
                    ppos[pcnt++] = k;
                }
            }
            if (!ok) break;
            int match = -1;
            for (uint32_t t = 0; t < n_tmpls; t++) {
                if (tmpls[t].len == L && segs_struct_equal(in, tmpls[t].start, a, L)) {
                    match = (int)t;
                    break;
                }
            }
            if (match < 0) {
                if (n_tmpls >= COVE_PS4_MAX_TEMPLATES) break;
                tmpls[n_tmpls].start = a;
                tmpls[n_tmpls].len = L;
                tmpls[n_tmpls].param_count = pcnt;
                memcpy(tmpls[n_tmpls].param_pos, ppos, sizeof(ppos));
                n_tmpls++;
            }
            cur++;
        }
        if (cur - s > best_s1 - best_s0) {
            best_s0 = s;
            best_s1 = cur;
        }
        s = (cur > s) ? cur : (s + 1);
    }

    uint32_t num_steps = best_s1 - best_s0;
    if (num_steps < 16) return 1;

    /* Verify no jumps cross into [run_start, run_end) */
    uint32_t run_start = seg_marks[best_s0];
    uint32_t run_end = seg_marks[best_s1];
    for (uint32_t i = 0; i < n; i++) {
        if (in[i].op == IR_JZ || in[i].op == IR_JMP) {
            if (in[i].imm > run_start && in[i].imm < run_end) return 1;
        }
    }

    /* Rebuild templates & extract steps */
    tmpl_info_t tmpls[COVE_PS4_MAX_TEMPLATES];
    uint32_t n_tmpls = 0;
    cove_param_step_t *steps = (cove_param_step_t *)calloc(num_steps, sizeof(cove_param_step_t));
    if (!steps) return 0;

    /* Track constant-valued params per template for constant specialization! */
    uint8_t  const_seen[COVE_PS4_MAX_TEMPLATES][3];
    uint8_t  const_same[COVE_PS4_MAX_TEMPLATES][3];
    uint32_t const_val[COVE_PS4_MAX_TEMPLATES][3];
    memset(const_seen, 0, sizeof(const_seen));
    memset(const_same, 0, sizeof(const_same));
    memset(const_val, 0, sizeof(const_val));

    for (uint32_t idx = 0; idx < num_steps; idx++) {
        uint32_t a = seg_marks[best_s0 + idx];
        uint32_t b = seg_marks[best_s0 + idx + 1];
        uint32_t L = b - a;
        int match = -1;
        for (uint32_t t = 0; t < n_tmpls; t++) {
            if (tmpls[t].len == L && segs_struct_equal(in, tmpls[t].start, a, L)) {
                match = (int)t;
                break;
            }
        }
        if (match < 0) {
            match = (int)n_tmpls++;
            tmpls[match].start = a;
            tmpls[match].len = L;
            tmpls[match].param_count = 0;
            for (uint32_t k = 0; k < L; k++) {
                if (inst_has_imm_param(in[a + k].op))
                    tmpls[match].param_pos[tmpls[match].param_count++] = k;
            }
        }
        steps[idx].tmpl_id = (uint32_t)match;
        uint32_t pvals[3] = {0, 0, 0};
        for (uint32_t p = 0; p < tmpls[match].param_count; p++) {
            uint32_t v = in[a + tmpls[match].param_pos[p]].imm;
            pvals[p] = v;
            if (!const_seen[match][p]) {
                const_seen[match][p] = 1;
                const_same[match][p] = 1;
                const_val[match][p] = v;
            } else if (const_val[match][p] != v) {
                const_same[match][p] = 0;
            }
        }
        steps[idx].p0 = pvals[0];
        steps[idx].p1 = pvals[1];
        steps[idx].p2 = pvals[2];
    }

    /* Emit new instruction array:
     *   [0 .. run_start)
     *   IR_PARAM_LOOP(dst=0, imm=num_steps)
     *   [run_end .. n)   (ends with IR_RET)
     *   <template bodies appended after IR_RET so straight-line execution never falls into them!>
     */
    uint32_t prefix_len = run_start;
    uint32_t suffix_len = n - run_end;
    uint32_t tmpl_total_len = 0;
    for (uint32_t t = 0; t < n_tmpls; t++) {
        /* Reserve up to 2x length for IR_LOAD_PARAM + binary op rewrite */
        tmpl_total_len += tmpls[t].len * 2 + 2;
    }

    cove_ir_inst_t *out = (cove_ir_inst_t *)malloc((size_t)(prefix_len + 1 + suffix_len + tmpl_total_len + 16) * sizeof(cove_ir_inst_t));
    cove_param_loop_meta_t *pl = (cove_param_loop_meta_t *)calloc(1, sizeof(cove_param_loop_meta_t));
    if (!out || !pl) { free(out); free(pl); free(steps); return 0; }

    memcpy(out, in, prefix_len * sizeof(cove_ir_inst_t));
    uint32_t out_n = prefix_len;
    out[out_n++] = (cove_ir_inst_t){ IR_PARAM_LOOP, 0, 0, 0, num_steps };

    int32_t suffix_delta = (int32_t)out_n - (int32_t)run_end;
    for (uint32_t i = run_end; i < n; i++) {
        cove_ir_inst_t ins = in[i];
        if (ins.op == IR_JZ || ins.op == IR_JMP || ins.op == IR_LOOP_END) {
            if (ins.imm >= run_end) ins.imm = (uint32_t)((int32_t)ins.imm + suffix_delta);
        }
        out[out_n++] = ins;
    }
    /* Remap any prefix jumps targeting >= run_end */
    for (uint32_t i = 0; i < prefix_len; i++) {
        if (out[i].op == IR_JZ || out[i].op == IR_JMP) {
            if (out[i].imm >= run_end) out[i].imm = (uint32_t)((int32_t)out[i].imm + suffix_delta);
        }
    }

    /* Append parameterized template bodies after main IR_RET.
     * For any non-constant param slot `p`: emit IR_LOAD_PARAM into a scratch register (63)
     * and convert the *_IMM op into the corresponding reg-reg op!
     * For any constant param slot `p` (const_same == 1): keep the fast *_IMM op with baked constant! */
    pl->step_offset = 0;
    pl->step_count = num_steps;
    pl->template_count = n_tmpls;
    const uint8_t scratch_r = COVE_PS4_MAX_REGS - 1; /* 63; MSL codegen will use direct `_ps.pX`! */

    for (uint32_t t = 0; t < n_tmpls; t++) {
        pl->tmpl_pc[t] = out_n;
        uint32_t a = tmpls[t].start;
        uint32_t L = tmpls[t].len;
        uint32_t p_idx = 0;
        for (uint32_t k = 0; k < L; k++) {
            cove_ir_inst_t ins = in[a + k];
            if (inst_has_imm_param(ins.op)) {
                uint32_t cur_p = p_idx++;
                if (const_same[t][cur_p]) {
                    /* Constant across all steps -> bake constant directly! */
                    ins.imm = const_val[t][cur_p];
                    out[out_n++] = ins;
                } else if (ins.op == IR_LOAD_IMM) {
                    out[out_n++] = (cove_ir_inst_t){ IR_LOAD_PARAM, ins.dst, (uint8_t)cur_p, 0, 0 };
                } else {
                    out[out_n++] = (cove_ir_inst_t){ IR_LOAD_PARAM, scratch_r, (uint8_t)cur_p, 0, 0 };
                    uint8_t reg_op = ins.op;
                    switch (ins.op) {
                    case IR_ADD_I_IMM: reg_op = IR_ADD_I; break;
                    case IR_MUL_I_IMM: reg_op = IR_MUL_I; break;
                    case IR_MOD_I_IMM: reg_op = IR_MOD_I; break;
                    case IR_AND_I_IMM: reg_op = IR_AND_I; break;
                    case IR_ADD_F_IMM: reg_op = IR_ADD_F; break;
                    case IR_SUB_F_IMM: reg_op = IR_SUB_F; break;
                    case IR_MUL_F_IMM: reg_op = IR_MUL_F; break;
                    case IR_DIV_F_IMM: reg_op = IR_DIV_F; break;
                    case IR_LT_I_IMM:  reg_op = IR_LT_I;  break;
                    case IR_GE_I_IMM:  reg_op = IR_GE_I;  break;
                    case IR_LT_F_IMM:  reg_op = IR_LT_F;  break;
                    case IR_LE_F_IMM:  reg_op = IR_LE_F;  break;
                    case IR_GT_F_IMM:  reg_op = IR_GT_F;  break;
                    case IR_GE_F_IMM:  reg_op = IR_GE_F;  break;
                    default: break;
                    }
                    out[out_n++] = (cove_ir_inst_t){ reg_op, ins.dst, ins.src1, scratch_r, 0 };
                }
            } else {
                out[out_n++] = ins;
            }
        }
        pl->tmpl_len[t] = out_n - pl->tmpl_pc[t];
    }

    free(in);
    *io_insts = out;
    *io_count = out_n;
    *out_ploops = pl;
    *out_ploop_count = 1;
    *out_psteps = steps;
    *out_pstep_count = num_steps;
    return 1;
}

static uint64_t fnv1a_bytes(uint64_t h, const void *data, size_t len) {
    const uint8_t *p = (const uint8_t *)data;
    for (size_t i = 0; i < len; i++) {
        h ^= p[i];
        h *= 1099511628211ULL;
    }
    return h;
}

cove_ps4_program_t *cove_ps4_compile_tokens(
    const cove_ps4_tok_t *tokens,
    size_t                token_count,
    int                   m,
    int                   n,
    const float          *domain,
    const float          *range)
{
    if (!tokens || token_count == 0 || m <= 0 || m > COVE_PS4_MAX_IO ||
        n <= 0 || n > COVE_PS4_MAX_IO)
        return NULL;

    compiler_t c;
    memset(&c, 0, sizeof(c));
    c.tokens = tokens;
    c.tok_count = token_count;
    c.m = m;
    c.n = n;
    c.max_reg_used = (uint32_t)m;
    for (int i = 0; i < m; i++) {
        c.stack[i] = make_reg(VTYPE_REAL, (uint8_t)i);
    }
    c.sp = m;

    compile_block(&c, 0, 0);
    if (c.err || c.sp < n) {
        free(c.insts);
        free(c.seg_marks);
        return NULL;
    }

    /* Convert top n outputs to REAL and materialize them into output registers */
    uint8_t out_regs[COVE_PS4_MAX_IO];
    memset(out_regs, 0, sizeof(out_regs));
    for (int i = n - 1; i >= 0; i--) {
        sym_val_t v;
        if (!sym_pop(&c, &v)) { free(c.insts); free(c.seg_marks); return NULL; }
        uint64_t keep = 0;
        for (int j = i + 1; j < n; j++) keep |= (1ULL << out_regs[j]);
        v = to_real(&c, v, keep);
        uint8_t r = materialize(&c, &v, keep);
        out_regs[i] = r;
    }
    comp_emit(&c, IR_RET, 0, 0, 0, 0);
    if (c.err) {
        free(c.insts);
        free(c.seg_marks);
        return NULL;
    }

    uint64_t est_ops = c.inst_count;

    /* Pass A: Roll identical blocks + exact-bit cycle analysis */
    cove_loop_meta_t *metas = NULL;
    uint32_t meta_count = 0;
    if (!roll_identical_loops(&c.insts, &c.inst_count, &metas, &meta_count, c.seg_marks, &c.seg_mark_count)) {
        free(c.insts);
        free(c.seg_marks);
        return NULL;
    }

    /* Pass B: Roll parameterized blocks into compact table loops */
    cove_param_loop_meta_t *ploops = NULL;
    uint32_t ploop_count = 0;
    cove_param_step_t *psteps = NULL;
    uint32_t pstep_count = 0;
    if (!roll_param_loops(&c.insts, &c.inst_count, c.seg_marks, c.seg_mark_count,
                          &ploops, &ploop_count, &psteps, &pstep_count)) {
        free(c.insts);
        free(c.seg_marks);
        free(metas);
        return NULL;
    }
    free(c.seg_marks);

    cove_ps4_program_t *prog = (cove_ps4_program_t *)calloc(1, sizeof(cove_ps4_program_t));
    if (!prog) {
        free(c.insts); free(metas); free(ploops); free(psteps);
        return NULL;
    }
    prog->m = m;
    prog->n = n;
    for (int i = 0; i < m * 2; i++) prog->domain[i] = domain ? domain[i] : ((i & 1) ? 1.0f : 0.0f);
    for (int i = 0; i < n * 2; i++) prog->range[i] = range ? range[i] : ((i & 1) ? 1.0f : 0.0f);
    memcpy(prog->out_regs, out_regs, sizeof(out_regs));
    prog->max_regs = c.max_reg_used;
    if (ploop_count > 0 && prog->max_regs < COVE_PS4_MAX_REGS) {
        /* Bytecode interpreter uses scratch reg 63 for IR_LOAD_PARAM */
        prog->max_regs = COVE_PS4_MAX_REGS;
    }
    prog->insts = c.insts;
    prog->inst_count = c.inst_count;
    prog->loop_metas = metas;
    prog->loop_meta_count = meta_count;
    prog->param_loops = ploops;
    prog->param_loop_count = ploop_count;
    prog->param_steps = psteps;
    prog->param_step_count = pstep_count;
    prog->estimated_ops_per_pixel = est_ops;

    if (ploop_count == 1) {
        uint32_t loop_pc = prog->inst_count, main_end = 0;
        while (main_end < prog->inst_count && prog->insts[main_end].op != IR_RET) {
            if (prog->insts[main_end].op == IR_PARAM_LOOP) loop_pc = main_end;
            main_end++;
        }
        prog->packed_steps = calloc(pstep_count ? pstep_count : 1, sizeof *prog->packed_steps);
        if (loop_pc < main_end && prog->packed_steps)
            cove_ps4_plan_ranges(prog, loop_pc, main_end, &prog->ranges, prog->packed_steps);
    }

    /* Hash the instructions and proven ranges. Table values arrive separately in a buffer. */
    uint64_t h = 14695981039346656037ULL;
    h = fnv1a_bytes(h, &prog->m, sizeof(prog->m));
    h = fnv1a_bytes(h, &prog->n, sizeof(prog->n));
    h = fnv1a_bytes(h, prog->out_regs, (size_t)prog->n);
    h = fnv1a_bytes(h, prog->insts, prog->inst_count * sizeof(cove_ir_inst_t));
    if (meta_count > 0)
        h = fnv1a_bytes(h, metas, meta_count * sizeof(cove_loop_meta_t));
    if (ploop_count > 0)
        h = fnv1a_bytes(h, ploops, ploop_count * sizeof(cove_param_loop_meta_t));
    h = fnv1a_bytes(h, &prog->ranges, sizeof prog->ranges);
    prog->ir_hash = h;

    return prog;
}

cove_ps4_program_t *cove_ps4_compile_text(
    const char  *ps_source,
    size_t       ps_len,
    int          m,
    int          n,
    const float *domain,
    const float *range)
{
    cove_ps4_tok_t *toks = NULL;
    size_t cnt = 0;
    if (!cove_ps4_parse_text_to_tokens(ps_source, ps_len, &toks, &cnt))
        return NULL;
    cove_ps4_program_t *prog = cove_ps4_compile_tokens(toks, cnt, m, n, domain, range);
    free(toks);
    return prog;
}

void cove_ps4_get_stats(const cove_ps4_program_t *prog, cove_ps4_stats_t *out_stats) {
    if (!prog || !out_stats) return;
    memset(out_stats, 0, sizeof(*out_stats));
    out_stats->inst_count = prog->inst_count;
    out_stats->param_count = prog->param_step_count;
    out_stats->template_count = prog->param_loop_count > 0 ? prog->param_loops[0].template_count : 0;
    out_stats->max_regs = prog->max_regs;
    for (uint32_t i = 0; i < prog->inst_count; i++) {
        if (prog->insts[i].op == IR_LOOP_BEGIN) out_stats->rolled_loops++;
    }
    out_stats->cycle_accel_loops = prog->loop_meta_count;
    out_stats->estimated_ops_per_pixel = prog->estimated_ops_per_pixel;
}

void cove_ps4_free(cove_ps4_program_t *prog) {
    if (!prog) return;
    free(prog->insts);
    free(prog->loop_metas);
    free(prog->param_loops);
    free(prog->param_steps);
    free(prog->packed_steps);
    free(prog);
}

/* ============================================================================
 * 6. CPU Evaluator for Compiled Register-Bytecode (testing & CPU fallback)
 * ============================================================================ */

static void exec_ir_single(const cove_ir_inst_t *ins, uint32_t *regs, const uint32_t *cur_params) {
    uint8_t d = ins->dst, s1 = ins->src1, s2 = ins->src2;
    uint32_t imm = ins->imm;
    switch (ins->op) {
    case IR_NOP: break;
    case IR_MOV: regs[d] = regs[s1]; break;
    case IR_LOAD_IMM: regs[d] = imm; break;
    case IR_LOAD_PARAM: regs[d] = cur_params[s1]; break;
    case IR_CVI_F: regs[d] = (uint32_t)ps_f2i(u2f(regs[s1])); break;
    case IR_CVR_I: regs[d] = f2u((float)(int32_t)regs[s1]); break;
    case IR_ADD_I: regs[d] = (uint32_t)ps_addi((int32_t)regs[s1], (int32_t)regs[s2]); break;
    case IR_ADD_I_IMM: regs[d] = (uint32_t)ps_addi((int32_t)regs[s1], (int32_t)imm); break;
    case IR_SUB_I: regs[d] = (uint32_t)ps_subi((int32_t)regs[s1], (int32_t)regs[s2]); break;
    case IR_MUL_I: regs[d] = (uint32_t)ps_muli((int32_t)regs[s1], (int32_t)regs[s2]); break;
    case IR_MUL_I_IMM: regs[d] = (uint32_t)ps_muli((int32_t)regs[s1], (int32_t)imm); break;
    case IR_IDIV_I: regs[d] = (uint32_t)ps_idivi((int32_t)regs[s1], (int32_t)regs[s2]); break;
    case IR_MOD_I: regs[d] = (uint32_t)ps_modi((int32_t)regs[s1], (int32_t)regs[s2]); break;
    case IR_MOD_I_IMM: regs[d] = (uint32_t)ps_modi((int32_t)regs[s1], (int32_t)imm); break;
    case IR_NEG_I: regs[d] = (uint32_t)ps_negi((int32_t)regs[s1]); break;
    case IR_ABS_I: regs[d] = (uint32_t)ps_absi((int32_t)regs[s1]); break;
    case IR_AND_I: regs[d] = regs[s1] & regs[s2]; break;
    case IR_AND_I_IMM: regs[d] = regs[s1] & imm; break;
    case IR_OR_I: regs[d] = regs[s1] | regs[s2]; break;
    case IR_XOR_I: regs[d] = regs[s1] ^ regs[s2]; break;
    case IR_NOT_I: regs[d] = ~regs[s1]; break;
    case IR_BITSHIFT_I: regs[d] = (uint32_t)ps_bitshifti((int32_t)regs[s1], (int32_t)regs[s2]); break;
    case IR_ADD_F: regs[d] = f2u(ps_sanitize_real(u2f(regs[s1]) + u2f(regs[s2]))); break;
    case IR_ADD_F_IMM: regs[d] = f2u(ps_sanitize_real(u2f(regs[s1]) + u2f(imm))); break;
    case IR_SUB_F: regs[d] = f2u(ps_sanitize_real(u2f(regs[s1]) - u2f(regs[s2]))); break;
    case IR_SUB_F_IMM: regs[d] = f2u(ps_sanitize_real(u2f(regs[s1]) - u2f(imm))); break;
    case IR_MUL_F: regs[d] = f2u(ps_sanitize_real(u2f(regs[s1]) * u2f(regs[s2]))); break;
    case IR_MUL_F_IMM: regs[d] = f2u(ps_sanitize_real(u2f(regs[s1]) * u2f(imm))); break;
    case IR_DIV_F: regs[d] = f2u(ps_divf(u2f(regs[s1]), u2f(regs[s2]))); break;
    case IR_DIV_F_IMM: regs[d] = f2u(ps_divf(u2f(regs[s1]), u2f(imm))); break;
    case IR_NEG_F: regs[d] = f2u(ps_sanitize_real(-u2f(regs[s1]))); break;
    case IR_ABS_F: regs[d] = f2u(ps_sanitize_real(fabsf(u2f(regs[s1])))); break;
    case IR_CEIL_F: regs[d] = f2u(ps_sanitize_real(ceilf(u2f(regs[s1])))); break;
    case IR_FLOOR_F: regs[d] = f2u(ps_sanitize_real(floorf(u2f(regs[s1])))); break;
    case IR_ROUND_F: regs[d] = f2u(ps_roundf(u2f(regs[s1]))); break;
    case IR_TRUNC_F: regs[d] = f2u(ps_truncf(u2f(regs[s1]))); break;
    case IR_SQRT_F: regs[d] = f2u(ps_sanitize_real(sqrtf(u2f(regs[s1])))); break;
    case IR_EXP_F: regs[d] = f2u(ps_expf(u2f(regs[s1]), u2f(regs[s2]))); break;
    case IR_LN_F: regs[d] = f2u(ps_sanitize_real(logf(u2f(regs[s1])))); break;
    case IR_LOG_F: regs[d] = f2u(ps_sanitize_real(log10f(u2f(regs[s1])))); break;
    case IR_SIN_F: regs[d] = f2u(ps_sanitize_real(sinf(u2f(regs[s1]) / COVE_FZ_RADIAN))); break;
    case IR_COS_F: regs[d] = f2u(ps_sanitize_real(cosf(u2f(regs[s1]) / COVE_FZ_RADIAN))); break;
    case IR_ATAN_F: regs[d] = f2u(ps_atanf(u2f(regs[s1]), u2f(regs[s2]))); break;
    case IR_EQ_I: regs[d] = (regs[s1] == regs[s2]) ? 1u : 0u; break;
    case IR_NE_I: regs[d] = (regs[s1] != regs[s2]) ? 1u : 0u; break;
    case IR_LT_I: regs[d] = ((int32_t)regs[s1] < (int32_t)regs[s2]) ? 1u : 0u; break;
    case IR_LE_I: regs[d] = ((int32_t)regs[s1] <= (int32_t)regs[s2]) ? 1u : 0u; break;
    case IR_GT_I: regs[d] = ((int32_t)regs[s1] > (int32_t)regs[s2]) ? 1u : 0u; break;
    case IR_GE_I: regs[d] = ((int32_t)regs[s1] >= (int32_t)regs[s2]) ? 1u : 0u; break;
    case IR_LT_I_IMM: regs[d] = ((int32_t)regs[s1] < (int32_t)imm) ? 1u : 0u; break;
    case IR_GE_I_IMM: regs[d] = ((int32_t)regs[s1] >= (int32_t)imm) ? 1u : 0u; break;
    case IR_EQ_F: regs[d] = (u2f(regs[s1]) == u2f(regs[s2])) ? 1u : 0u; break;
    case IR_NE_F: regs[d] = (u2f(regs[s1]) != u2f(regs[s2])) ? 1u : 0u; break;
    case IR_LT_F: regs[d] = (u2f(regs[s1]) < u2f(regs[s2])) ? 1u : 0u; break;
    case IR_LE_F: regs[d] = (u2f(regs[s1]) <= u2f(regs[s2])) ? 1u : 0u; break;
    case IR_GT_F: regs[d] = (u2f(regs[s1]) > u2f(regs[s2])) ? 1u : 0u; break;
    case IR_GE_F: regs[d] = (u2f(regs[s1]) >= u2f(regs[s2])) ? 1u : 0u; break;
    case IR_LT_F_IMM: regs[d] = (u2f(regs[s1]) < u2f(imm)) ? 1u : 0u; break;
    case IR_LE_F_IMM: regs[d] = (u2f(regs[s1]) <= u2f(imm)) ? 1u : 0u; break;
    case IR_GT_F_IMM: regs[d] = (u2f(regs[s1]) > u2f(imm)) ? 1u : 0u; break;
    case IR_GE_F_IMM: regs[d] = (u2f(regs[s1]) >= u2f(imm)) ? 1u : 0u; break;
    case IR_AND_B: regs[d] = (regs[s1] && regs[s2]) ? 1u : 0u; break;
    case IR_OR_B:  regs[d] = (regs[s1] || regs[s2]) ? 1u : 0u; break;
    case IR_XOR_B: regs[d] = ((regs[s1] != 0) ^ (regs[s2] != 0)) ? 1u : 0u; break;
    case IR_NOT_B: regs[d] = (regs[s1] == 0) ? 1u : 0u; break;
    default: break;
    }
}

int cove_ps4_eval_program_cpu(
    const cove_ps4_program_t *prog,
    const float              *in_vals,
    float                    *out_vals)
{
    if (!prog || !in_vals || !out_vals) return 0;
    uint32_t regs[COVE_PS4_MAX_REGS];
    memset(regs, 0, sizeof(regs));
    for (int i = 0; i < prog->m; i++) {
        float x = ps_clampf(in_vals[i], prog->domain[2 * i], prog->domain[2 * i + 1]);
        regs[i] = f2u(ps_sanitize_real(x));
    }

    uint32_t loop_rem[COVE_PS4_MAX_LOOP_DEPTH];
    uint32_t loop_pow[COVE_PS4_MAX_LOOP_DEPTH];
    uint32_t loop_lam[COVE_PS4_MAX_LOOP_DEPTH];
    uint32_t loop_saved_s[COVE_PS4_MAX_LOOP_DEPTH][COVE_PS4_MAX_STATE_REGS];
    uint32_t loop_saved_c[COVE_PS4_MAX_LOOP_DEPTH];
    int lsp = 0;

    uint32_t pc = 0;
    uint32_t dummy_params[3] = {0, 0, 0};
    while (pc < prog->inst_count) {
        const cove_ir_inst_t *ins = &prog->insts[pc++];
        if (ins->op == IR_RET) break;
        if (ins->op == IR_JMP) { pc = ins->imm; continue; }
        if (ins->op == IR_JZ) { if (regs[ins->src1] == 0) pc = ins->imm; continue; }
        if (ins->op == IR_LOOP_BEGIN) {
            int d = lsp++;
            loop_rem[d] = ins->imm;
            loop_pow[d] = 1;
            loop_lam[d] = 0;
            if (ins->dst != 0xFF && ins->dst < prog->loop_meta_count) {
                const cove_loop_meta_t *m = &prog->loop_metas[ins->dst];
                for (uint32_t k = 0; k < m->num_state_regs; k++)
                    loop_saved_s[d][k] = regs[m->state_regs[k]];
                if (m->has_counter) loop_saved_c[d] = regs[m->counter_reg];
            }
            continue;
        }
        if (ins->op == IR_LOOP_END) {
            int d = lsp - 1;
            loop_rem[d]--;
            if (loop_rem[d] == 0) { lsp--; continue; }
            if (ins->dst != 0xFF && ins->dst < prog->loop_meta_count) {
                const cove_loop_meta_t *m = &prog->loop_metas[ins->dst];
                loop_lam[d]++;
                int same = 1;
                for (uint32_t k = 0; k < m->num_state_regs; k++) {
                    if (regs[m->state_regs[k]] != loop_saved_s[d][k]) { same = 0; break; }
                }
                if (same) {
                    uint32_t period = loop_lam[d];
                    uint32_t skip = loop_rem[d] / period;
                    if (m->has_counter && skip > 0) {
                        int32_t delta = ps_subi((int32_t)regs[m->counter_reg], (int32_t)loop_saved_c[d]);
                        regs[m->counter_reg] = (uint32_t)ps_addi((int32_t)regs[m->counter_reg],
                                                                  ps_muli((int32_t)skip, delta));
                    }
                    loop_rem[d] -= skip * period;
                    if (loop_rem[d] == 0) { lsp--; continue; }
                }
                if (loop_lam[d] == loop_pow[d]) {
                    for (uint32_t k = 0; k < m->num_state_regs; k++)
                        loop_saved_s[d][k] = regs[m->state_regs[k]];
                    if (m->has_counter) loop_saved_c[d] = regs[m->counter_reg];
                    loop_pow[d] <<= 1;
                    loop_lam[d] = 0;
                }
            }
            pc = ins->imm + 1;
            continue;
        }
        if (ins->op == IR_PARAM_LOOP) {
            const cove_param_loop_meta_t *pl = &prog->param_loops[ins->dst];
            for (uint32_t st = 0; st < pl->step_count; st++) {
                const cove_param_step_t *ps = &prog->param_steps[pl->step_offset + st];
                uint32_t pv[3] = { ps->p0, ps->p1, ps->p2 };
                uint32_t tpc = pl->tmpl_pc[ps->tmpl_id];
                uint32_t tlen = pl->tmpl_len[ps->tmpl_id];
                for (uint32_t k = 0; k < tlen; k++)
                    exec_ir_single(&prog->insts[tpc + k], regs, pv);
            }
            continue;
        }
        exec_ir_single(ins, regs, dummy_params);
    }

    for (int i = 0; i < prog->n; i++) {
        float x = u2f(regs[prog->out_regs[i]]);
        out_vals[i] = ps_clampf(x, prog->range[2 * i], prog->range[2 * i + 1]);
    }
    return 1;
}

/* ============================================================================
 * 7. Runtime Metal Shading Language (MSL) Codegen (100% General, Structured)
 * ============================================================================ */

typedef struct {
    char  *buf;
    size_t len;
    size_t cap;
    int    err;
} sbuf_t;

static void sb_printf(sbuf_t *sb, const char *fmt, ...) {
    if (sb->err) return;
    va_list ap, ap2;
    va_start(ap, fmt);
    va_copy(ap2, ap);
    int need = vsnprintf(NULL, 0, fmt, ap);
    va_end(ap);
    if (need < 0) { va_end(ap2); sb->err = 1; return; }
    if (sb->len + (size_t)need + 1 > sb->cap) {
        size_t ncap = sb->cap ? sb->cap * 2 : 4096;
        while (ncap < sb->len + (size_t)need + 1) ncap *= 2;
        char *nb = (char *)realloc(sb->buf, ncap);
        if (!nb) { va_end(ap2); sb->err = 1; return; }
        sb->buf = nb;
        sb->cap = ncap;
    }
    vsnprintf(sb->buf + sb->len, (size_t)need + 1, fmt, ap2);
    va_end(ap2);
    sb->len += (size_t)need;
}

static void emit_msl_inst(sbuf_t *sb, const cove_ir_inst_t *ins, int in_param_tmpl) {
    uint8_t d = ins->dst, s1 = ins->src1, s2 = ins->src2;
    uint32_t imm = ins->imm;
    (void)in_param_tmpl;
    switch (ins->op) {
    case IR_NOP: break;
    case IR_MOV:        sb_printf(sb, "r%u = r%u;\n", d, s1); break;
    case IR_LOAD_IMM:   sb_printf(sb, "r%u = %uu;\n", d, imm); break;
    case IR_LOAD_PARAM:
        if (s1 == 0) sb_printf(sb, "r%u = _ps.p0;\n", d);
        else if (s1 == 1) sb_printf(sb, "r%u = _ps.p1;\n", d);
        else sb_printf(sb, "r%u = _ps.p2;\n", d);
        break;
    case IR_CVI_F:      sb_printf(sb, "r%u = as_type<uint>(ps_f2i(as_type<float>(r%u)));\n", d, s1); break;
    case IR_CVR_I:      sb_printf(sb, "r%u = as_type<uint>(float(int(r%u)));\n", d, s1); break;
    case IR_ADD_I:      sb_printf(sb, "r%u = r%u + r%u;\n", d, s1, s2); break;
    case IR_ADD_I_IMM:  sb_printf(sb, "r%u = r%u + %uu;\n", d, s1, imm); break;
    case IR_SUB_I:      sb_printf(sb, "r%u = r%u - r%u;\n", d, s1, s2); break;
    case IR_MUL_I:      sb_printf(sb, "r%u = r%u * r%u;\n", d, s1, s2); break;
    case IR_MUL_I_IMM:  sb_printf(sb, "r%u = r%u * %uu;\n", d, s1, imm); break;
    case IR_IDIV_I:     sb_printf(sb, "r%u = as_type<uint>(ps_idiv(int(r%u), int(r%u)));\n", d, s1, s2); break;
    case IR_MOD_I:      sb_printf(sb, "r%u = as_type<uint>(ps_mod(int(r%u), int(r%u)));\n", d, s1, s2); break;
    case IR_MOD_I_IMM: {
        int32_t dv = (int32_t)imm;
        if (dv > 1 && (dv & (dv - 1)) == 0) {
            uint32_t mask = (uint32_t)(dv - 1);
            sb_printf(sb, "{ int _a = int(r%u); r%u = as_type<uint>(_a >= 0 ? (_a & %d) : -((-_a) & %d)); }\n",
                      s1, d, (int)mask, (int)mask);
        } else if (dv > 1) {
            uint32_t magic = 0, shift = 0;
            compute_u31_div_magic((uint32_t)dv, &magic, &shift);
            sb_printf(sb, "r%u = ps_mod_const(int(r%u), %uu, %uu, %uu);\n",
                      d, s1, (uint32_t)dv, magic, shift);
        } else {
            sb_printf(sb, "r%u = as_type<uint>(ps_mod(int(r%u), %d));\n", d, s1, dv);
        }
        break;
    }
    case IR_NEG_I:      sb_printf(sb, "r%u = 0u - r%u;\n", d, s1); break;
    case IR_ABS_I:      sb_printf(sb, "{ int _a = int(r%u); r%u = _a < 0 ? (0u - uint(_a)) : uint(_a); }\n", s1, d); break;
    case IR_AND_I:      sb_printf(sb, "r%u = r%u & r%u;\n", d, s1, s2); break;
    case IR_AND_I_IMM:  sb_printf(sb, "r%u = r%u & %uu;\n", d, s1, imm); break;
    case IR_OR_I:       sb_printf(sb, "r%u = r%u | r%u;\n", d, s1, s2); break;
    case IR_XOR_I:      sb_printf(sb, "r%u = r%u ^ r%u;\n", d, s1, s2); break;
    case IR_NOT_I:      sb_printf(sb, "r%u = ~r%u;\n", d, s1); break;
    case IR_BITSHIFT_I: sb_printf(sb, "r%u = as_type<uint>(ps_bitshift(int(r%u), int(r%u)));\n", d, s1, s2); break;
    case IR_ADD_F:      sb_printf(sb, "r%u = as_type<uint>(ps_san(as_type<float>(r%u) + as_type<float>(r%u)));\n", d, s1, s2); break;
    case IR_ADD_F_IMM:  sb_printf(sb, "r%u = as_type<uint>(ps_san(as_type<float>(r%u) + as_type<float>(%uu)));\n", d, s1, imm); break;
    case IR_SUB_F:      sb_printf(sb, "r%u = as_type<uint>(ps_san(as_type<float>(r%u) - as_type<float>(r%u)));\n", d, s1, s2); break;
    case IR_SUB_F_IMM:  sb_printf(sb, "r%u = as_type<uint>(ps_san(as_type<float>(r%u) - as_type<float>(%uu)));\n", d, s1, imm); break;
    case IR_MUL_F:      sb_printf(sb, "r%u = as_type<uint>(ps_san(as_type<float>(r%u) * as_type<float>(r%u)));\n", d, s1, s2); break;
    case IR_MUL_F_IMM:  sb_printf(sb, "r%u = as_type<uint>(ps_san(as_type<float>(r%u) * as_type<float>(%uu)));\n", d, s1, imm); break;
    case IR_DIV_F:      sb_printf(sb, "r%u = as_type<uint>(ps_div(as_type<float>(r%u), as_type<float>(r%u)));\n", d, s1, s2); break;
    case IR_DIV_F_IMM:  sb_printf(sb, "r%u = as_type<uint>(ps_div(as_type<float>(r%u), as_type<float>(%uu)));\n", d, s1, imm); break;
    case IR_NEG_F:      sb_printf(sb, "r%u = as_type<uint>(ps_san(-as_type<float>(r%u)));\n", d, s1); break;
    case IR_ABS_F:      sb_printf(sb, "r%u = as_type<uint>(ps_san(fabs(as_type<float>(r%u))));\n", d, s1); break;
    case IR_CEIL_F:     sb_printf(sb, "r%u = as_type<uint>(ps_san(ceil(as_type<float>(r%u))));\n", d, s1); break;
    case IR_FLOOR_F:    sb_printf(sb, "r%u = as_type<uint>(ps_san(floor(as_type<float>(r%u))));\n", d, s1); break;
    case IR_ROUND_F:    sb_printf(sb, "r%u = as_type<uint>(ps_round(as_type<float>(r%u)));\n", d, s1); break;
    case IR_TRUNC_F:    sb_printf(sb, "r%u = as_type<uint>(ps_trunc(as_type<float>(r%u)));\n", d, s1); break;
    case IR_SQRT_F:     sb_printf(sb, "r%u = as_type<uint>(ps_sqrt(as_type<float>(r%u)));\n", d, s1); break;
    case IR_EXP_F:      sb_printf(sb, "r%u = as_type<uint>(ps_exp(as_type<float>(r%u), as_type<float>(r%u)));\n", d, s1, s2); break;
    case IR_LN_F:       sb_printf(sb, "r%u = as_type<uint>(ps_ln(as_type<float>(r%u)));\n", d, s1); break;
    case IR_LOG_F:      sb_printf(sb, "r%u = as_type<uint>(ps_log10(as_type<float>(r%u)));\n", d, s1); break;
    case IR_SIN_F:      sb_printf(sb, "r%u = as_type<uint>(ps_san(precise::sin(as_type<float>(r%u) / 57.2957795f)));\n", d, s1); break;
    case IR_COS_F:      sb_printf(sb, "r%u = as_type<uint>(ps_san(precise::cos(as_type<float>(r%u) / 57.2957795f)));\n", d, s1); break;
    case IR_ATAN_F:     sb_printf(sb, "r%u = as_type<uint>(ps_atan(as_type<float>(r%u), as_type<float>(r%u)));\n", d, s1, s2); break;
    case IR_EQ_I:       sb_printf(sb, "r%u = (r%u == r%u) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_NE_I:       sb_printf(sb, "r%u = (r%u != r%u) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_LT_I:       sb_printf(sb, "r%u = (int(r%u) < int(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_LE_I:       sb_printf(sb, "r%u = (int(r%u) <= int(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_GT_I:       sb_printf(sb, "r%u = (int(r%u) > int(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_GE_I:       sb_printf(sb, "r%u = (int(r%u) >= int(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_LT_I_IMM:   sb_printf(sb, "r%u = (int(r%u) < %d) ? 1u : 0u;\n", d, s1, (int32_t)imm); break;
    case IR_GE_I_IMM:   sb_printf(sb, "r%u = (int(r%u) >= %d) ? 1u : 0u;\n", d, s1, (int32_t)imm); break;
    case IR_EQ_F:       sb_printf(sb, "r%u = (as_type<float>(r%u) == as_type<float>(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_NE_F:       sb_printf(sb, "r%u = (as_type<float>(r%u) != as_type<float>(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_LT_F:       sb_printf(sb, "r%u = (as_type<float>(r%u) < as_type<float>(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_LE_F:       sb_printf(sb, "r%u = (as_type<float>(r%u) <= as_type<float>(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_GT_F:       sb_printf(sb, "r%u = (as_type<float>(r%u) > as_type<float>(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_GE_F:       sb_printf(sb, "r%u = (as_type<float>(r%u) >= as_type<float>(r%u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_LT_F_IMM:   sb_printf(sb, "r%u = (as_type<float>(r%u) < as_type<float>(%uu)) ? 1u : 0u;\n", d, s1, imm); break;
    case IR_LE_F_IMM:   sb_printf(sb, "r%u = (as_type<float>(r%u) <= as_type<float>(%uu)) ? 1u : 0u;\n", d, s1, imm); break;
    case IR_GT_F_IMM:   sb_printf(sb, "r%u = (as_type<float>(r%u) > as_type<float>(%uu)) ? 1u : 0u;\n", d, s1, imm); break;
    case IR_GE_F_IMM:   sb_printf(sb, "r%u = (as_type<float>(r%u) >= as_type<float>(%uu)) ? 1u : 0u;\n", d, s1, imm); break;
    case IR_AND_B:      sb_printf(sb, "r%u = (r%u != 0u && r%u != 0u) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_OR_B:       sb_printf(sb, "r%u = (r%u != 0u || r%u != 0u) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_XOR_B:      sb_printf(sb, "r%u = ((r%u != 0u) != (r%u != 0u)) ? 1u : 0u;\n", d, s1, s2); break;
    case IR_NOT_B:      sb_printf(sb, "r%u = (r%u == 0u) ? 1u : 0u;\n", d, s1); break;
    default: break;
    }
}

static int op_is_vec4_int(uint8_t op) {
    switch (op) {
    case IR_NOP:
    case IR_MOV:
    case IR_LOAD_IMM:
    case IR_LOAD_PARAM:
    case IR_ADD_I:
    case IR_ADD_I_IMM:
    case IR_SUB_I:
    case IR_MUL_I:
    case IR_MUL_I_IMM:
    case IR_MOD_I_IMM:
    case IR_NEG_I:
    case IR_ABS_I:
    case IR_AND_I:
    case IR_AND_I_IMM:
    case IR_OR_I:
    case IR_XOR_I:
    case IR_NOT_I:
        return 1;
    default:
        return 0;
    }
}

/* Emit one uint4-vectorized integer instruction inside an eligible IR_PARAM_LOOP template! */
static void emit_msl_inst_vec4(sbuf_t *sb, const cove_ir_inst_t *ins) {
    uint8_t d = ins->dst, s1 = ins->src1, s2 = ins->src2;
    uint32_t imm = ins->imm;
    switch (ins->op) {
    case IR_NOP: break;
    case IR_MOV:        sb_printf(sb, "      v%u = v%u;\n", d, s1); break;
    case IR_LOAD_IMM:   sb_printf(sb, "      v%u = uint4(%uu);\n", d, imm); break;
    case IR_LOAD_PARAM:
        if (s1 == 0) sb_printf(sb, "      v%u = uint4(_ps.p0);\n", d);
        else if (s1 == 1) sb_printf(sb, "      v%u = uint4(_ps.p1);\n", d);
        else sb_printf(sb, "      v%u = uint4(_ps.p2);\n", d);
        break;
    case IR_ADD_I:      sb_printf(sb, "      v%u = v%u + v%u;\n", d, s1, s2); break;
    case IR_ADD_I_IMM:  sb_printf(sb, "      v%u = v%u + %uu;\n", d, s1, imm); break;
    case IR_SUB_I:      sb_printf(sb, "      v%u = v%u - v%u;\n", d, s1, s2); break;
    case IR_MUL_I:      sb_printf(sb, "      v%u = v%u * v%u;\n", d, s1, s2); break;
    case IR_MUL_I_IMM:  sb_printf(sb, "      v%u = v%u * %uu;\n", d, s1, imm); break;
    case IR_MOD_I_IMM: {
        int32_t dv = (int32_t)imm;
        if (dv > 1 && (dv & (dv - 1)) == 0) {
            uint32_t mask = (uint32_t)(dv - 1);
            sb_printf(sb, "      v%u = ps_mod_pow2_4(as_type<int4>(v%u), %uu);\n", d, s1, mask);
        } else if (dv > 1) {
            uint32_t magic = 0, shift = 0;
            compute_u31_div_magic((uint32_t)dv, &magic, &shift);
            sb_printf(sb, "      v%u = ps_mod_const4(as_type<int4>(v%u), %uu, %uu, %uu);\n",
                      d, s1, (uint32_t)dv, magic, shift);
        } else {
            sb_printf(sb, "      v%u = uint4(as_type<uint>(ps_mod(int(v%u.x), %d)), as_type<uint>(ps_mod(int(v%u.y), %d)), as_type<uint>(ps_mod(int(v%u.z), %d)), as_type<uint>(ps_mod(int(v%u.w), %d)));\n",
                      d, s1, dv, s1, dv, s1, dv, s1, dv);
        }
        break;
    }
    case IR_NEG_I:      sb_printf(sb, "      v%u = 0u - v%u;\n", d, s1); break;
    case IR_ABS_I:      sb_printf(sb, "      { int4 _a = as_type<int4>(v%u); v%u = select(as_type<uint4>(_a), 0u - as_type<uint4>(_a), _a < 0); }\n", s1, d); break;
    case IR_AND_I:      sb_printf(sb, "      v%u = v%u & v%u;\n", d, s1, s2); break;
    case IR_AND_I_IMM:  sb_printf(sb, "      v%u = v%u & %uu;\n", d, s1, imm); break;
    case IR_OR_I:       sb_printf(sb, "      v%u = v%u | v%u;\n", d, s1, s2); break;
    case IR_XOR_I:      sb_printf(sb, "      v%u = v%u ^ v%u;\n", d, s1, s2); break;
    case IR_NOT_I:      sb_printf(sb, "      v%u = ~v%u;\n", d, s1); break;
    default: break;
    }
}

/* What an operand is called: a register of floats or of short integers, or a number of the table. */
static void put_operand(char *out, size_t size, char kind, uint8_t reg, int param) {
    if (param < 0) snprintf(out, size, "%c%u", kind, reg);
    else snprintf(out, size, "%cN(_p%d)", kind, param);
}

/* One template in floats below 2^24, see cove_metal_ps4_ranges.c. */
static void emit_msl_floats(sbuf_t *sb, const cove_ir_inst_t *ins, uint32_t len) {
    int param = -1; /* what the scratch register holds */
    for (uint32_t k = 0; k < len; k++) {
        uint8_t d = ins[k].dst;
        const uint8_t scratch = COVE_PS4_MAX_REGS - 1;
        char a[48], b[48];
        if (ins[k].op == IR_LOAD_PARAM && d == scratch) {
            param = ins[k].src1;
            continue;
        }
        put_operand(a, sizeof a, 'f', ins[k].src1, ins[k].src1 == scratch ? param : -1);
        put_operand(b, sizeof b, 'f', ins[k].src2, ins[k].src2 == scratch ? param : -1);
        switch (ins[k].op) {
        case IR_NOP: break;
        case IR_MOV:       sb_printf(sb, "f%u = %s;\n", d, a); break;
        case IR_LOAD_IMM:  sb_printf(sb, "f%u = fN(%d.0f);\n", d, (int32_t)ins[k].imm); break;
        case IR_LOAD_PARAM: sb_printf(sb, "f%u = fN(_p%u);\n", d, ins[k].src1); break;
        case IR_ADD_I:     sb_printf(sb, "f%u = %s + %s;\n", d, a, b); break;
        case IR_ADD_I_IMM: sb_printf(sb, "f%u = %s + fN(%d.0f);\n", d, a, (int32_t)ins[k].imm); break;
        case IR_SUB_I:     sb_printf(sb, "f%u = %s - %s;\n", d, a, b); break;
        case IR_NEG_I:     sb_printf(sb, "f%u = -%s;\n", d, a); break;
        case IR_MUL_I_IMM:
            snprintf(b, sizeof b, "fN(%d.0f)", (int32_t)ins[k].imm);
            /* fallthrough */
        case IR_MUL_I: {
            /* A sum that takes the place of the product is one step with it. */
            uint32_t next = k + 1;
            int number = param;
            if (next < len && ins[next].op == IR_LOAD_PARAM && ins[next].dst == scratch) number = ins[next++].src1;
            if (next < len && ins[next].op == IR_ADD_I && ins[next].dst == d && (ins[next].src1 == d) != (ins[next].src2 == d)) {
                uint8_t other = ins[next].src1 == d ? ins[next].src2 : ins[next].src1;
                char sum[48];
                put_operand(sum, sizeof sum, 'f', other, other == scratch ? number : -1);
                sb_printf(sb, "f%u = fN_fma(%s, %s, %s);\n", d, a, b, sum);
                param = number;
                k = next;
            } else if (k + 1 < len && ins[k + 1].op == IR_ADD_I_IMM && ins[k + 1].dst == d && ins[k + 1].src1 == d) {
                sb_printf(sb, "f%u = fN_fma(%s, %s, fN(%d.0f));\n", d, a, b, (int32_t)ins[++k].imm);
            } else {
                sb_printf(sb, "f%u = %s * %s;\n", d, a, b);
            }
            break;
        }
        case IR_MOD_I_IMM: {
            uint32_t bits;
            float per = 1.0f / (float)(int32_t)ins[k].imm;
            memcpy(&bits, &per, 4);
            sb_printf(sb, "f%u = fN_fma(fN_rint(%s * fN(as_type<float>(%uu))), fN(-%d.0f), %s);\n", d, a, bits, (int32_t)ins[k].imm, a);
            break;
        }
        default: sb->err = 1; break;
        }
    }
}

/* One template of which only the lowest 16 bits matter. */
static void emit_msl_shorts(sbuf_t *sb, const cove_ir_inst_t *ins, uint32_t len, uint32_t decisive) {
    int param = -1;
    for (uint32_t k = 0; k < len; k++) {
        uint8_t d = ins[k].dst;
        const uint8_t scratch = COVE_PS4_MAX_REGS - 1;
        uint32_t imm = ins[k].op == IR_MOD_I_IMM ? ins[k].imm - 1 : ins[k].imm & 0xffff;
        char a[48], b[48];
        if (ins[k].op == IR_LOAD_PARAM && d == scratch) {
            param = ins[k].src1;
            continue;
        }
        put_operand(a, sizeof a, 's', ins[k].src1, ins[k].src1 == scratch ? param : -1);
        put_operand(b, sizeof b, 's', ins[k].src2, ins[k].src2 == scratch ? param : -1);
        /* Taking off bits that do not decide can wait. */
        if ((ins[k].op == IR_AND_I_IMM || ins[k].op == IR_MOD_I_IMM) && (imm & decisive) == decisive) {
            if (d != ins[k].src1) sb_printf(sb, "s%u = %s;\n", d, a);
            continue;
        }
        switch (ins[k].op) {
        case IR_NOP: break;
        case IR_MOV:       sb_printf(sb, "s%u = %s;\n", d, a); break;
        case IR_LOAD_IMM:  sb_printf(sb, "s%u = sN(%u);\n", d, imm); break;
        case IR_LOAD_PARAM: sb_printf(sb, "s%u = sN(_p%u);\n", d, ins[k].src1); break;
        case IR_ADD_I:     sb_printf(sb, "s%u = %s + %s;\n", d, a, b); break;
        case IR_ADD_I_IMM: sb_printf(sb, "s%u = %s + sN(%u);\n", d, a, imm); break;
        case IR_SUB_I:     sb_printf(sb, "s%u = %s - %s;\n", d, a, b); break;
        case IR_MUL_I:     sb_printf(sb, "s%u = %s * %s;\n", d, a, b); break;
        case IR_MUL_I_IMM: sb_printf(sb, "s%u = %s * sN(%u);\n", d, a, imm); break;
        case IR_NEG_I:     sb_printf(sb, "s%u = sN(0) - %s;\n", d, a); break;
        case IR_AND_I:     sb_printf(sb, "s%u = %s & %s;\n", d, a, b); break;
        case IR_AND_I_IMM: case IR_MOD_I_IMM:
                           sb_printf(sb, "s%u = %s & sN(%u);\n", d, a, imm); break;
        case IR_OR_I:      sb_printf(sb, "s%u = %s | %s;\n", d, a, b); break;
        case IR_XOR_I:     sb_printf(sb, "s%u = %s ^ %s;\n", d, a, b); break;
        case IR_NOT_I:     sb_printf(sb, "s%u = ~%s;\n", d, a); break;
        default: sb->err = 1; break;
        }
    }
}

#define GROUPS 2 /* of four pixels, that a thread takes through the ranges; more compile longer and gain little */
static const char GROUP_NAMES[] = "vw"; /* what their registers are called */
static const char PARTS[] = "ab";

/* The wide vector whose parts are each what `part` makes of the parts of others: `$` is the name of one. */
static void emit_msl_parts(sbuf_t *sb, char kind, const char *part) {
    sb_printf(sb, " { return %cN(", kind);
    for (int g = 0; g < GROUPS; g++) {
        if (g) sb_printf(sb, ", ");
        for (const char *p = part; *p; p++) sb_printf(sb, "%c", *p == '$' ? PARTS[g] : *p);
    }
    sb_printf(sb, "); }\n");
}

/* A vector of all pixels of a thread, `f` of floats or `s` of 16-bit integers. Members, not an
 * array, so that it stays in registers. */
static void emit_msl_wide_type(sbuf_t *sb, char kind) {
    const char *one = kind == 's' ? "ushort" : "float";
    sb_printf(sb, "struct %cN { %s4 a, b; %cN(%s x) : a(x), b(x) {} %cN(%s4 x, %s4 y) : a(x), b(y) {} };\n",
              kind, one, kind, one, kind, one, one);
    for (const char *op = kind == 's' ? "+-*&|^" : "+-*"; *op; op++) {
        char part[] = "x.$ + y.$";
        part[4] = *op;
        sb_printf(sb, "static inline %cN operator%c(%cN x, %cN y)", kind, *op, kind, kind);
        emit_msl_parts(sb, kind, part);
    }
    if (kind == 's') {
        sb_printf(sb, "static inline sN operator~(sN x)");
        emit_msl_parts(sb, kind, "~x.$");
        return;
    }
    sb_printf(sb, "static inline fN operator-(fN x)");
    emit_msl_parts(sb, kind, "-x.$");
    sb_printf(sb, "static inline fN fN_fma(fN x, fN y, fN z)");
    emit_msl_parts(sb, kind, "fma(x.$, y.$, z.$)");
    sb_printf(sb, "static inline fN fN_rint(fN x)");
    emit_msl_parts(sb, kind, "rint(x.$)");
}

/* The whole table loop as the runs of `plan`, for registers that begin small enough. If some do not, `outside` says so. */
static void emit_msl_runs(sbuf_t *sb, const cove_ps4_program_t *prog, const cove_range_plan_t *plan) {
    const cove_param_loop_meta_t *pl = &prog->param_loops[0];
    uint32_t begin = 0;
    char decisive[24];
    snprintf(decisive, sizeof decisive, " & %uu", plan->decisive);
    sb_printf(sb, "      device const uint *_packed = (device const uint *)(param_steps + %uu);\n", prog->param_step_count);
    sb_printf(sb, "      if (true");
    for (int r = 0; r < 8; r++)
        if (plan->live >> r & 1)
            for (int g = 0; g < GROUPS; g++) sb_printf(sb, " && all(%c%d <= %uu)", GROUP_NAMES[g], r, plan->most[r]);
    sb_printf(sb, ") {\n");
    for (uint32_t i = 0; i < plan->count; i++) {
        const cove_range_run_t *run = &plan->runs[i];
        const char kind = run->modulus ? 'f' : 's';
        const char *type = run->modulus ? "float" : "ushort";
        sb_printf(sb, "      {\n");
        for (uint32_t r = 0; r < 8; r++) {
            sb_printf(sb, "      %cN %c%u = %cN(0);", kind, kind, r, kind);
            for (int g = 0; g < GROUPS && (plan->live >> r & 1); g++)
                sb_printf(sb, " %c%u.%c = %s4(%c%u);", kind, r, PARTS[g], type, GROUP_NAMES[g], r);
            sb_printf(sb, "\n");
        }
        uint32_t at = run->id_bits;
        sb_printf(sb, "      for (uint _pi = %uu; _pi < %uu; _pi++) {\n", begin, run->end);
        sb_printf(sb, "        const uint _p = _packed[_pi];\n");
        for (int k = 0; k < 3; k++) {
            if (run->bits[k]) sb_printf(sb, "        const %s _p%d = %s(int(extract_bits(_p, %uu, %uu)) + %d);\n", type, k, type, at, run->bits[k], run->least[k]);
            else sb_printf(sb, "        const %s _p%d = %d;\n", type, k, run->least[k]);
            at += run->bits[k];
        }
        sb_printf(sb, "        switch (_p & %uu) {\n", (1u << run->id_bits) - 1);
        for (uint32_t t = 0; t < pl->template_count; t++) {
            if (!(run->templates >> t & 1)) continue;
            sb_printf(sb, "        case %uu: {\n", t);
            if (run->modulus) emit_msl_floats(sb, &prog->insts[pl->tmpl_pc[t]], pl->tmpl_len[t]);
            else emit_msl_shorts(sb, &prog->insts[pl->tmpl_pc[t]], pl->tmpl_len[t], plan->decisive);
            sb_printf(sb, "          break; }\n");
        }
        sb_printf(sb, "        default: break;\n        }\n      }\n");
        begin = run->end;
        for (uint32_t r = 0; r < 8; r++) {
            if (!(plan->live >> r & 1)) continue;
            for (int g = 0; g < GROUPS; g++) {
                char v = GROUP_NAMES[g];
                if (run->remainders >> r & 1)
                    sb_printf(sb, "      %c%u = uint4(select(f%u.%c, f%u.%c + %u.0f, f%u.%c < 0.0f));\n", v, r, r, PARTS[g], r, PARTS[g], run->modulus, r, PARTS[g]);
                else
                    sb_printf(sb, "      %c%u = uint4(%c%u.%c)%s;\n", v, r, kind, r, PARTS[g], run->modulus ? "" : decisive);
            }
        }
        sb_printf(sb, "      }\n");
    }
    sb_printf(sb, "      } else {\n        *outside = 1u;\n      }\n");
}

/* Check if a program qualifies for 4-pixel-per-thread uint4 ILP vectorization:
 * - Single top-level IR_PARAM_LOOP (>= 64 steps)
 * - Compact register footprint (<= 8 registers)
 * - Every template instruction is a pure vectorizable integer/bitwise/const-mod op */
static int can_emit_vec4_param_loop(const cove_ps4_program_t *prog, uint32_t main_end, uint32_t reg_cnt, uint32_t *out_pl_pc) {
    if (prog->param_loop_count != 1 || reg_cnt > 8) return 0;
    const cove_param_loop_meta_t *pl = &prog->param_loops[0];
    if (pl->step_count < 64) return 0;
    uint32_t pc = 0;
    int found = 0;
    uint32_t pl_pc = 0;
    while (pc < main_end) {
        uint8_t op = prog->insts[pc].op;
        if (op == IR_JZ) {
            uint32_t target = prog->insts[pc].imm;
            if (target <= pc || target > main_end) return 0;
            if (target > pc + 1 && prog->insts[target - 1].op == IR_JMP) {
                uint32_t end_pc = prog->insts[target - 1].imm;
                if (end_pc < target || end_pc > main_end) return 0;
                pc = end_pc;
            } else {
                pc = target;
            }
            continue;
        }
        if (op == IR_LOOP_BEGIN) {
            int depth = 1;
            pc++;
            while (pc < main_end && depth > 0) {
                if (prog->insts[pc].op == IR_LOOP_BEGIN) depth++;
                else if (prog->insts[pc].op == IR_LOOP_END) depth--;
                pc++;
            }
            continue;
        }
        if (op == IR_PARAM_LOOP) {
            if (found) return 0;
            found = 1;
            pl_pc = pc;
        }
        pc++;
    }
    if (!found) return 0;
    /* Verify every template op is vectorizable */
    for (uint32_t t = 0; t < pl->template_count; t++) {
        uint32_t tpc = pl->tmpl_pc[t], tlen = pl->tmpl_len[t];
        for (uint32_t k = 0; k < tlen; k++) {
            const cove_ir_inst_t *ti = &prog->insts[tpc + k];
            if (!op_is_vec4_int(ti->op)) return 0;
        }
    }
    *out_pl_pc = pl_pc;
    return 1;
}

/* Emit a straight-line / structured range [pc_start .. pc_end) as clean structured MSL. */
static void emit_msl_range(sbuf_t *sb, const cove_ps4_program_t *prog, uint32_t pc_start, uint32_t pc_end, int disable_cycle_accel) {
    uint32_t pc = pc_start;
    while (pc < pc_end && !sb->err) {
        const cove_ir_inst_t *ins = &prog->insts[pc];
        if (ins->op == IR_RET) break;
        if (ins->op == IR_JZ) {
            uint32_t target = ins->imm;
            if (target <= pc || target > pc_end) { sb->err = 1; return; }
            if (target > pc + 1 && prog->insts[target - 1].op == IR_JMP) {
                uint32_t end_pc = prog->insts[target - 1].imm;
                if (end_pc < target || end_pc > pc_end) { sb->err = 1; return; }
                sb_printf(sb, "if (r%u != 0u) {\n", ins->src1);
                emit_msl_range(sb, prog, pc + 1, target - 1, disable_cycle_accel);
                sb_printf(sb, "} else {\n");
                emit_msl_range(sb, prog, target, end_pc, disable_cycle_accel);
                sb_printf(sb, "}\n");
                pc = end_pc;
            } else {
                sb_printf(sb, "if (r%u != 0u) {\n", ins->src1);
                emit_msl_range(sb, prog, pc + 1, target, disable_cycle_accel);
                sb_printf(sb, "}\n");
                pc = target;
            }
            continue;
        }
        if (ins->op == IR_LOOP_BEGIN) {
            uint32_t end_pc = pc + 1;
            int depth = 1;
            while (end_pc < pc_end && depth > 0) {
                if (prog->insts[end_pc].op == IR_LOOP_BEGIN) depth++;
                else if (prog->insts[end_pc].op == IR_LOOP_END) depth--;
                if (depth > 0) end_pc++;
            }
            if (depth != 0) { sb->err = 1; return; }
            uint32_t count = ins->imm;
            int use_cycle = (!disable_cycle_accel && ins->dst != 0xFF && ins->dst < prog->loop_meta_count);
            if (use_cycle) {
                const cove_loop_meta_t *m = &prog->loop_metas[ins->dst];
                sb_printf(sb, "{\n  uint _rem = %uu, _pow = 1u, _lam = 0u;\n", count);
                for (uint32_t k = 0; k < m->num_state_regs; k++)
                    sb_printf(sb, "  uint _s%u = r%u;\n", k, m->state_regs[k]);
                if (m->has_counter)
                    sb_printf(sb, "  uint _sc = r%u;\n", m->counter_reg);
                sb_printf(sb, "  while (_rem > 0u) {\n");
                emit_msl_range(sb, prog, pc + 1, end_pc, disable_cycle_accel);
                sb_printf(sb, "    _rem--; if (_rem == 0u) break; _lam++;\n");
                sb_printf(sb, "    if (");
                for (uint32_t k = 0; k < m->num_state_regs; k++) {
                    if (k > 0) sb_printf(sb, " && ");
                    sb_printf(sb, "r%u == _s%u", m->state_regs[k], k);
                }
                sb_printf(sb, ") {\n");
                sb_printf(sb, "      uint _skip = _rem / _lam;\n");
                if (m->has_counter) {
                    sb_printf(sb, "      r%u = r%u + _skip * (r%u - _sc);\n",
                              m->counter_reg, m->counter_reg, m->counter_reg);
                }
                sb_printf(sb, "      _rem -= _skip * _lam; if (_rem == 0u) break;\n");
                sb_printf(sb, "    }\n");
                sb_printf(sb, "    if (_lam == _pow) {\n");
                for (uint32_t k = 0; k < m->num_state_regs; k++)
                    sb_printf(sb, "      _s%u = r%u;\n", k, m->state_regs[k]);
                if (m->has_counter)
                    sb_printf(sb, "      _sc = r%u;\n", m->counter_reg);
                sb_printf(sb, "      _pow <<= 1; _lam = 0u;\n");
                sb_printf(sb, "    }\n  }\n}\n");
            } else {
                sb_printf(sb, "for (uint _li_%u = 0u; _li_%u < %uu; _li_%u++) {\n", pc, pc, count, pc);
                emit_msl_range(sb, prog, pc + 1, end_pc, disable_cycle_accel);
                sb_printf(sb, "}\n");
            }
            pc = end_pc + 1;
            continue;
        }
        if (ins->op == IR_PARAM_LOOP) {
            const cove_param_loop_meta_t *pl = &prog->param_loops[ins->dst];
            /* Direct uniform device reads via Apple Silicon L1 broadcast cache (zero TG barriers!). */
            sb_printf(sb, "for (uint _pi = 0u; _pi < %uu; _pi++) {\n", pl->step_count);
            sb_printf(sb, "  const cove_param_step_t _ps = param_steps[%uu + _pi];\n", pl->step_offset);
            if (pl->template_count == 1) {
                uint32_t tpc = pl->tmpl_pc[0], tlen = pl->tmpl_len[0];
                for (uint32_t k = 0; k < tlen; k++) {
                    const cove_ir_inst_t *ti = &prog->insts[tpc + k];
                    if (ti->op == IR_LOAD_PARAM && ti->dst == COVE_PS4_MAX_REGS - 1 && k + 1 < tlen) {
                        const cove_ir_inst_t *nx = &prog->insts[tpc + k + 1];
                        const char *pfield = (ti->src1 == 0) ? "_ps.p0" : (ti->src1 == 1) ? "_ps.p1" : "_ps.p2";
                        if (nx->op == IR_ADD_I && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                            sb_printf(sb, "  r%u = r%u + %s;\n", nx->dst, nx->src1, pfield); k++; continue;
                        }
                        if (nx->op == IR_MUL_I && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                            sb_printf(sb, "  r%u = r%u * %s;\n", nx->dst, nx->src1, pfield); k++; continue;
                        }
                        if (nx->op == IR_AND_I && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                            sb_printf(sb, "  r%u = r%u & %s;\n", nx->dst, nx->src1, pfield); k++; continue;
                        }
                        if (nx->op == IR_ADD_F && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                            sb_printf(sb, "  r%u = as_type<uint>(ps_san(as_type<float>(r%u) + as_type<float>(%s)));\n", nx->dst, nx->src1, pfield); k++; continue;
                        }
                        if (nx->op == IR_MUL_F && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                            sb_printf(sb, "  r%u = as_type<uint>(ps_san(as_type<float>(r%u) * as_type<float>(%s)));\n", nx->dst, nx->src1, pfield); k++; continue;
                        }
                    }
                    emit_msl_inst(sb, ti, 1);
                }
            } else {
                sb_printf(sb, "  switch (_ps.tmpl_id) {\n");
                for (uint32_t t = 0; t < pl->template_count; t++) {
                    sb_printf(sb, "  case %uu: {\n", t);
                    uint32_t tpc = pl->tmpl_pc[t], tlen = pl->tmpl_len[t];
                    for (uint32_t k = 0; k < tlen; k++) {
                        const cove_ir_inst_t *ti = &prog->insts[tpc + k];
                        if (ti->op == IR_LOAD_PARAM && ti->dst == COVE_PS4_MAX_REGS - 1 && k + 1 < tlen) {
                            const cove_ir_inst_t *nx = &prog->insts[tpc + k + 1];
                            const char *pfield = (ti->src1 == 0) ? "_ps.p0" : (ti->src1 == 1) ? "_ps.p1" : "_ps.p2";
                            if (nx->op == IR_ADD_I && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                                sb_printf(sb, "    r%u = r%u + %s;\n", nx->dst, nx->src1, pfield); k++; continue;
                            }
                            if (nx->op == IR_MUL_I && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                                sb_printf(sb, "    r%u = r%u * %s;\n", nx->dst, nx->src1, pfield); k++; continue;
                            }
                            if (nx->op == IR_AND_I && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                                sb_printf(sb, "    r%u = r%u & %s;\n", nx->dst, nx->src1, pfield); k++; continue;
                            }
                            if (nx->op == IR_ADD_F && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                                sb_printf(sb, "    r%u = as_type<uint>(ps_san(as_type<float>(r%u) + as_type<float>(%s)));\n", nx->dst, nx->src1, pfield); k++; continue;
                            }
                            if (nx->op == IR_MUL_F && nx->src2 == COVE_PS4_MAX_REGS - 1) {
                                sb_printf(sb, "    r%u = as_type<uint>(ps_san(as_type<float>(r%u) * as_type<float>(%s)));\n", nx->dst, nx->src1, pfield); k++; continue;
                            }
                        }
                        emit_msl_inst(sb, ti, 1);
                    }
                    sb_printf(sb, "    break; }\n");
                }
                sb_printf(sb, "  default: break;\n  }\n");
            }
            sb_printf(sb, "}\n");
            pc++;
            continue;
        }
        emit_msl_inst(sb, ins, 0);
        pc++;
    }
}

/* Compute minimal actual register array size needed for MSL codegen (ignoring fused scratch 63). */
static uint32_t compute_msl_reg_count(const cove_ps4_program_t *prog) {
    uint32_t max_r = (uint32_t)prog->m;
    for (int i = 0; i < prog->n; i++) {
        if ((uint32_t)prog->out_regs[i] + 1 > max_r) max_r = (uint32_t)prog->out_regs[i] + 1;
    }
    for (uint32_t i = 0; i < prog->inst_count; i++) {
        const cove_ir_inst_t *ins = &prog->insts[i];
        uint64_t rm, wm;
        inst_rw_masks(ins, &rm, &wm);
        uint64_t both = rm | wm;
        if (prog->param_loop_count > 0) both &= ~(1ULL << (COVE_PS4_MAX_REGS - 1));
        while (both) {
            uint32_t r = (uint32_t)__builtin_ctzll(both);
            if (r + 1 > max_r) max_r = r + 1;
            both &= both - 1;
        }
    }
    if (max_r < 4) max_r = 4;
    if (max_r > COVE_PS4_MAX_REGS) max_r = COVE_PS4_MAX_REGS;
    return max_r;
}

static void emit_msl_color_accum(sbuf_t *sb, const cove_ps4_program_t *prog, const char *acc_suffix) {
    sb_printf(sb, "      float cr = 0.0f, cg = 0.0f, cb = 0.0f;\n");
    if (prog->n >= 3) {
        sb_printf(sb,
            "      if (u.colorspace == 0u) {\n"
            "        cr = clamp(as_type<float>(r%u), u.fn_rng[0], u.fn_rng[1]);\n"
            "        cg = clamp(as_type<float>(r%u), u.fn_rng[2], u.fn_rng[3]);\n"
            "        cb = clamp(as_type<float>(r%u), u.fn_rng[4], u.fn_rng[5]);\n"
            "      } else if (u.colorspace == 1u) {\n"
            "        float g = clamp(as_type<float>(r%u), u.fn_rng[0], u.fn_rng[1]);\n"
            "        cr = cg = cb = g;\n",
            prog->out_regs[0], prog->out_regs[1], prog->out_regs[2], prog->out_regs[0]);
        if (prog->n >= 4) {
            sb_printf(sb,
                "      } else if (u.colorspace == 2u) {\n"
                "        float c = clamp(as_type<float>(r%u), u.fn_rng[0], u.fn_rng[1]);\n"
                "        float m = clamp(as_type<float>(r%u), u.fn_rng[2], u.fn_rng[3]);\n"
                "        float y = clamp(as_type<float>(r%u), u.fn_rng[4], u.fn_rng[5]);\n"
                "        float k = clamp(as_type<float>(r%u), u.fn_rng[6], u.fn_rng[7]);\n"
                "        cr = (1.0f - c) * (1.0f - k); cg = (1.0f - m) * (1.0f - k); cb = (1.0f - y) * (1.0f - k);\n",
                prog->out_regs[0], prog->out_regs[1], prog->out_regs[2], prog->out_regs[3]);
        }
        sb_printf(sb, "      }\n");
    } else {
        sb_printf(sb,
            "      float g = clamp(as_type<float>(r%u), u.fn_rng[0], u.fn_rng[1]);\n"
            "      cr = cg = cb = g;\n", prog->out_regs[0]);
    }
    sb_printf(sb,
        "      acc_r%s += clamp(cr, 0.0f, 1.0f); acc_g%s += clamp(cg, 0.0f, 1.0f); acc_b%s += clamp(cb, 0.0f, 1.0f);\n"
        "      covered%s++;\n", acc_suffix, acc_suffix, acc_suffix, acc_suffix);
}

/* The table loop, four lanes wide. */
static void emit_msl_table_loop(sbuf_t *sb, const cove_ps4_program_t *prog) {
    const cove_param_loop_meta_t *pl = &prog->param_loops[0];
    sb_printf(sb, "      for (uint _pi = 0u; _pi < %uu; _pi++) {\n", pl->step_count);
    sb_printf(sb, "        const cove_param_step_t _ps = param_steps[%uu + _pi];\n", pl->step_offset);
    if (pl->template_count == 1) {
        uint32_t tpc = pl->tmpl_pc[0], tlen = pl->tmpl_len[0];
        for (uint32_t k = 0; k < tlen; k++) {
            const cove_ir_inst_t *ti = &prog->insts[tpc + k];
            if (ti->op == IR_LOAD_PARAM && ti->dst == COVE_PS4_MAX_REGS - 1 && k + 1 < tlen) {
                const cove_ir_inst_t *nx = &prog->insts[tpc + k + 1];
                const char *pf = (ti->src1 == 0) ? "_ps.p0" : (ti->src1 == 1) ? "_ps.p1" : "_ps.p2";
                if (nx->op == IR_ADD_I && nx->src2 == COVE_PS4_MAX_REGS - 1) { sb_printf(sb, "        v%u = v%u + %s;\n", nx->dst, nx->src1, pf); k++; continue; }
                if (nx->op == IR_MUL_I && nx->src2 == COVE_PS4_MAX_REGS - 1) { sb_printf(sb, "        v%u = v%u * %s;\n", nx->dst, nx->src1, pf); k++; continue; }
                if (nx->op == IR_AND_I && nx->src2 == COVE_PS4_MAX_REGS - 1) { sb_printf(sb, "        v%u = v%u & %s;\n", nx->dst, nx->src1, pf); k++; continue; }
            }
            emit_msl_inst_vec4(sb, ti);
        }
    } else {
        sb_printf(sb, "        switch (_ps.tmpl_id) {\n");
        for (uint32_t t = 0; t < pl->template_count; t++) {
            sb_printf(sb, "        case %uu: {\n", t);
            uint32_t tpc = pl->tmpl_pc[t], tlen = pl->tmpl_len[t];
            for (uint32_t k = 0; k < tlen; k++) {
                const cove_ir_inst_t *ti = &prog->insts[tpc + k];
                if (ti->op == IR_LOAD_PARAM && ti->dst == COVE_PS4_MAX_REGS - 1 && k + 1 < tlen) {
                    const cove_ir_inst_t *nx = &prog->insts[tpc + k + 1];
                    const char *pf = (ti->src1 == 0) ? "_ps.p0" : (ti->src1 == 1) ? "_ps.p1" : "_ps.p2";
                    if (nx->op == IR_ADD_I && nx->src2 == COVE_PS4_MAX_REGS - 1) { sb_printf(sb, "          v%u = v%u + %s;\n", nx->dst, nx->src1, pf); k++; continue; }
                    if (nx->op == IR_MUL_I && nx->src2 == COVE_PS4_MAX_REGS - 1) { sb_printf(sb, "          v%u = v%u * %s;\n", nx->dst, nx->src1, pf); k++; continue; }
                    if (nx->op == IR_AND_I && nx->src2 == COVE_PS4_MAX_REGS - 1) { sb_printf(sb, "          v%u = v%u & %s;\n", nx->dst, nx->src1, pf); k++; continue; }
                }
                emit_msl_inst_vec4(sb, ti);
            }
            sb_printf(sb, "          break; }\n");
        }
        sb_printf(sb, "        default: break;\n        }\n");
    }
    sb_printf(sb, "      }\n");
}

char *cove_ps4_generate_msl(const cove_ps4_program_t *prog, int mode_points, int disable_cycle_accel, int *out_vec4) {
    if (out_vec4) *out_vec4 = 0;
    if (!prog) return NULL;
    uint32_t main_end = prog->inst_count;
    for (uint32_t i = 0; i < prog->inst_count; i++) {
        if (prog->insts[i].op == IR_RET) { main_end = i; break; }
    }
    uint32_t reg_cnt = compute_msl_reg_count(prog);
    if (prog->param_loop_count > 0) {
        const cove_param_loop_meta_t *pl = &prog->param_loops[0];
        for (uint32_t t = 0; t < pl->template_count; t++) {
            uint32_t tpc = pl->tmpl_pc[t], tlen = pl->tmpl_len[t];
            for (uint32_t k = 0; k < tlen; k++) {
                const cove_ir_inst_t *ti = &prog->insts[tpc + k];
                if (ti->op == IR_LOAD_PARAM && ti->dst == COVE_PS4_MAX_REGS - 1) {
                    int fused = 0;
                    if (k + 1 < tlen) {
                        uint8_t nop = prog->insts[tpc + k + 1].op;
                        if (prog->insts[tpc + k + 1].src2 == COVE_PS4_MAX_REGS - 1 &&
                            (nop == IR_ADD_I || nop == IR_MUL_I || nop == IR_AND_I ||
                             nop == IR_ADD_F || nop == IR_MUL_F))
                            fused = 1;
                    }
                    if (!fused) reg_cnt = COVE_PS4_MAX_REGS;
                }
            }
        }
    }

    uint32_t pl_pc = 0;
    int use_vec4 = (!mode_points && can_emit_vec4_param_loop(prog, main_end, reg_cnt, &pl_pc)) ? (prog->ranges.count ? 4 * GROUPS : 4) : 0;
    if (out_vec4) *out_vec4 = use_vec4;

    sbuf_t sb;
    memset(&sb, 0, sizeof(sb));

    sb_printf(&sb,
        "#include <metal_stdlib>\n"
        "using namespace metal;\n"
        "struct cove_param_step_t { uint tmpl_id; uint p0; uint p1; uint p2; };\n"
        "struct cove_ps4_gpu_uniforms_t {\n"
        "  uint width; uint height; uint stride_bytes; uint pix_format; uint colorspace;\n"
        "  uint supersample; uint m; uint n; uint inst_count; uint max_regs;\n"
        "  uint clip_to_domain; uint use_bg; uint bg_r; uint bg_g; uint bg_b; uint disable_cycle_accel;\n"
        "  float inv_a_hi; float inv_a_lo; float inv_b_hi; float inv_b_lo;\n"
        "  float inv_c_hi; float inv_c_lo; float inv_d_hi; float inv_d_lo;\n"
        "  float inv_e_hi; float inv_e_lo; float inv_f_hi; float inv_f_lo;\n"
        "  float shade_dom[4];\n"
        "  float fn_dom[32];\n"
        "  float fn_rng[32];\n"
        "  uchar out_regs[16];\n"
        "};\n"
        "static inline float ps_san(float x) { return select(clamp(x, -FLT_MAX, FLT_MAX), 1.0f, isnan(x)); }\n"
        "static inline int ps_f2i(float f) { if (isnan(f)) return 0; if (f >= 2147483648.0f) return INT_MAX; if (f <= -2147483648.0f) return INT_MIN; return int(f); }\n"
        "static inline int ps_idiv(int a, int b) { if (b == 0) return a < 0 ? INT_MIN : INT_MAX; if (a == INT_MIN && b == -1) return INT_MAX; return a / b; }\n"
        "static inline int ps_mod(int a, int b) { if (b == 0) return a < 0 ? INT_MIN : INT_MAX; if (a == INT_MIN && b == -1) return 0; return a %% b; }\n"
        "static inline uint ps_mod_const(int a, uint d, uint magic, uint shift) { uint ua = (a >= 0) ? uint(a) : (0u - uint(a)); uint q = mulhi(ua, magic) >> shift; uint rem = ua - q * d; return (a >= 0) ? rem : (0u - rem); }\n"
        "static inline uint4 ps_mod_const4(int4 a, uint d, uint magic, uint shift) { uint4 ua = select(0u - as_type<uint4>(a), as_type<uint4>(a), a >= 0); uint4 q = mulhi(ua, magic) >> shift; uint4 rem = ua - q * d; return select(0u - rem, rem, a >= 0); }\n"
        "static inline uint4 ps_mod_pow2_4(int4 a, uint mask) { uint4 ua = select(0u - as_type<uint4>(a), as_type<uint4>(a), a >= 0); uint4 rem = ua & mask; return select(0u - rem, rem, a >= 0); }\n"
        "static inline int ps_bitshift(int a, int s) { if (s > 0 && s < 32) return int(uint(a) << s); if (s < 0 && s > -32) return int(uint(a) >> (-s)); return a; }\n"
        "static inline float ps_div(float a, float b) { if (fabs(b) >= FLT_EPSILON) return ps_san(a / b); return ((a < 0.0f) != (b < 0.0f)) ? -FLT_MAX : FLT_MAX; }\n"
        "static inline float ps_round(float r) { return ps_san(r >= 0.0f ? floor(r + 0.5f) : ceil(r - 0.5f)); }\n"
        "static inline float ps_trunc(float r) { return ps_san(r >= 0.0f ? floor(r) : ceil(r)); }\n"
        "static inline float ps_sqrt(float r) { return r < 0.0f ? 1.0f : ps_san(precise::sqrt(r)); }\n"
        "static inline float ps_ln(float r) { if (r < 0.0f) return 1.0f; if (r == 0.0f) return -FLT_MAX; return ps_san(precise::log(r)); }\n"
        "static inline float ps_log10(float r) { if (r < 0.0f) return 1.0f; if (r == 0.0f) return -FLT_MAX; return ps_san(precise::log10(r)); }\n"
        "static inline float ps_atan(float num, float den) { float m = max(fabs(num), fabs(den)); if (m > 0x1p60f) { num *= 0x1p-100f; den *= 0x1p-100f; } else if (m > 0.0f && m < 0x1p-60f) { num *= 0x1p100f; den *= 0x1p100f; } float r = precise::atan2(num, den) * 57.2957795f; if (r < 0.0f || (num < 0.0f && den > 0.0f && r == 0.0f)) r += 360.0f; return ps_san(r); }\n"
        "static inline float ps_exp(float a, float b) {\n"
        "  if (a == 0.0f) { if (b == 0.0f) return 1.0f; return b > 0.0f ? 0.0f : FLT_MAX; }\n"
        "  if (a < 0.0f) { float fl = floor(b); if (fl != b) return 1.0f; float p = precise::pow(-a, b); return (int(fl) & 1) ? ps_san(-p) : ps_san(p); }\n"
        "  return ps_san(precise::pow(a, b));\n"
        "}\n"
        "static inline float dd_affine(float hi_a, float lo_a, float x, float hi_c, float lo_c, float y, float hi_e, float lo_e) {\n"
        "  float p1 = hi_a * x; float e1 = fma(hi_a, x, -p1) + lo_a * x;\n"
        "  float p2 = hi_c * y; float e2 = fma(hi_c, y, -p2) + lo_c * y;\n"
        "  float s = p1 + p2 + hi_e;\n"
        "  return s + (e1 + e2 + lo_e);\n"
        "}\n");

    if (mode_points) {
        sb_printf(&sb,
            "kernel void ps4_jit_points(\n"
            "    constant cove_ps4_gpu_uniforms_t &u [[buffer(0)]],\n"
            "    device const cove_param_step_t *param_steps [[buffer(1)]],\n"
            "    device const float *inputs [[buffer(2)]],\n"
            "    device float *outputs [[buffer(3)]],\n"
            "    uint gid [[thread_position_in_grid]])\n"
            "{\n"
            "  if (gid >= u.width) return;\n");
        for (uint32_t i = 0; i < reg_cnt; i++) sb_printf(&sb, "  uint r%u = 0u;\n", i);
        for (int i = 0; i < prog->m; i++) {
            sb_printf(&sb, "  r%d = as_type<uint>(ps_san(clamp(inputs[gid * %uu + %uu], u.fn_dom[%d], u.fn_dom[%d])));\n",
                      i, (uint32_t)prog->m, (uint32_t)i, 2 * i, 2 * i + 1);
        }
        emit_msl_range(&sb, prog, 0, main_end, disable_cycle_accel);
        for (int i = 0; i < prog->n; i++) {
            sb_printf(&sb, "  outputs[gid * %uu + %uu] = clamp(as_type<float>(r%u), u.fn_rng[%d], u.fn_rng[%d]);\n",
                      (uint32_t)prog->n, (uint32_t)i, prog->out_regs[i], 2 * i, 2 * i + 1);
        }
        sb_printf(&sb, "}\n");
    } else if (use_vec4) {
        /* Kernel of 4 pixels per thread, or more if the table has ranges, for straight-line parameterized table loops!
         * Statically unrolled .x/.y/.z/.w lanes so LLVM keeps ONLY live state vectors in registers! */
        const uint32_t lanes = (uint32_t)use_vec4;
        /* With many lanes this saves far more compiling than it costs. */
        const char *apart = prog->ranges.count ? "__attribute__((noinline)) " : "";
        sb_printf(&sb,
            "struct ps4_regs { uint r[%u]; };\n"
            "/* 0: no pixel, or nothing there; 1: the background; 2: to be computed */\n"
            "static %sint ps4_before(constant cove_ps4_gpu_uniforms_t &u, uint x, float sx, float py, thread ps4_regs &regs) {\n"
            "  if (x >= u.width) return 0;\n"
            "  float px = float(x) + sx;\n"
            "  float du = dd_affine(u.inv_a_hi, u.inv_a_lo, px, u.inv_c_hi, u.inv_c_lo, py, u.inv_e_hi, u.inv_e_lo);\n"
            "  float dv = dd_affine(u.inv_b_hi, u.inv_b_lo, px, u.inv_d_hi, u.inv_d_lo, py, u.inv_f_hi, u.inv_f_lo);\n"
            "  if (u.clip_to_domain != 0u && (du < u.shade_dom[0] || du > u.shade_dom[1] || dv < u.shade_dom[2] || dv > u.shade_dom[3]))\n"
            "    return u.use_bg != 0u ? 1 : 0;\n", reg_cnt, apart);
        for (uint32_t i = 0; i < reg_cnt; i++) sb_printf(&sb, "  uint r%u = 0u;\n", i);
        sb_printf(&sb,
            "  r0 = as_type<uint>(ps_san(clamp(du, u.fn_dom[0], u.fn_dom[1])));\n"
            "  if (u.m >= 2u) r1 = as_type<uint>(ps_san(clamp(dv, u.fn_dom[2], u.fn_dom[3])));\n");
        emit_msl_range(&sb, prog, 0, pl_pc, disable_cycle_accel);
        for (uint32_t i = 0; i < reg_cnt; i++) sb_printf(&sb, "  regs.r[%u] = r%u;\n", i, i);
        sb_printf(&sb,
            "  return 2;\n"
            "}\n"
            "static %sfloat4 ps4_after(constant cove_ps4_gpu_uniforms_t &u, ps4_regs regs) {\n"
            "  float acc_r = 0.0f, acc_g = 0.0f, acc_b = 0.0f; uint covered = 0u;\n", apart);
        for (uint32_t i = 0; i < reg_cnt; i++) sb_printf(&sb, "  uint r%u = regs.r[%u];\n", i, i);
        emit_msl_range(&sb, prog, pl_pc + 1, main_end, disable_cycle_accel);
        emit_msl_color_accum(&sb, prog, "");
        sb_printf(&sb,
            "  return float4(acc_r, acc_g, acc_b, float(covered));\n"
            "}\n");
        if (prog->ranges.count) {
            emit_msl_wide_type(&sb, 'f');
            emit_msl_wide_type(&sb, 's');
        }
        sb_printf(&sb,
            "kernel void ps4_jit_shade(\n"
            "    constant cove_ps4_gpu_uniforms_t &u [[buffer(0)]],\n"
            "    device const cove_param_step_t *param_steps [[buffer(1)]],\n"
            "    device uchar *out_pixels [[buffer(2)]],\n"
            "    device uint *outside [[buffer(3)]],\n"
            "    uint2 gid [[thread_position_in_grid]])\n"
            "{\n"
            "  uint bx = gid.x * %uu;\n"
            "  if (bx >= u.width || gid.y >= u.height) return;\n"
            "  uint ss = u.supersample;\n"
            "  float inv_ss = 1.0f / float(ss);\n"
            "  const float4 bg = float4(float(u.bg_r) / 255.0f, float(u.bg_g) / 255.0f, float(u.bg_b) / 255.0f, 1.0f);\n"
            "  float4 acc[%u] = {};\n"
            "  for (uint sy = 0u; sy < ss; sy++) {\n"
            "    float py = float(gid.y) + (float(sy) + 0.5f) * inv_ss;\n"
            "    for (uint sx = 0u; sx < ss; sx++) {\n"
            "      const float at = (float(sx) + 0.5f) * inv_ss;\n"
            "      ps4_regs regs;\n"
            "      int found[%u];\n", lanes, lanes, lanes);
        for (uint32_t ln = 0; ln < lanes; ln++) {
            if (ln % 4 == 0)
                for (uint32_t i = 0; i < reg_cnt; i++) sb_printf(&sb, "      uint4 %c%u = uint4(0u);\n", GROUP_NAMES[ln / 4], i);
            sb_printf(&sb, "      found[%u] = ps4_before(u, bx + %uu, at, py, regs);\n      if (found[%u] == 2) {", ln, ln, ln);
            for (uint32_t i = 0; i < reg_cnt; i++) sb_printf(&sb, " %c%u.%c = regs.r[%u];", GROUP_NAMES[ln / 4], i, "xyzw"[ln % 4], i);
            sb_printf(&sb, " }\n      if (found[%u] == 1) acc[%u] += bg;\n", ln, ln);
        }
        if (prog->ranges.count) emit_msl_runs(&sb, prog, &prog->ranges);
        else emit_msl_table_loop(&sb, prog);
        for (uint32_t ln = 0; ln < lanes; ln++) {
            sb_printf(&sb, "      if (found[%u] == 2) {", ln);
            for (uint32_t i = 0; i < reg_cnt; i++) sb_printf(&sb, " regs.r[%u] = %c%u.%c;", i, GROUP_NAMES[ln / 4], i, "xyzw"[ln % 4]);
            sb_printf(&sb, " acc[%u] += ps4_after(u, regs); }\n", ln);
        }
        sb_printf(&sb,
            "    }\n"
            "  }\n"
            "  for (uint i = 0u; i < %uu; i++) {\n"
            "    if (acc[i].w == 0.0f) continue;\n"
            "    float norm = 1.0f / acc[i].w;\n"
            "    uint off = gid.y * u.stride_bytes + (bx + i) * u.pix_format;\n"
            "    out_pixels[off + 0u] = uchar(clamp(acc[i].x * norm * 255.0f + 0.5f, 0.0f, 255.0f));\n"
            "    out_pixels[off + 1u] = uchar(clamp(acc[i].y * norm * 255.0f + 0.5f, 0.0f, 255.0f));\n"
            "    out_pixels[off + 2u] = uchar(clamp(acc[i].z * norm * 255.0f + 0.5f, 0.0f, 255.0f));\n"
            "    if (u.pix_format == 4u) out_pixels[off + 3u] = 255u;\n"
            "  }\n"
            "}\n", lanes);
    } else {
        /* Clean scalarized 1-pixel/thread kernel (zero array indirection, zero TG memory!). */
        sb_printf(&sb,
            "kernel void ps4_jit_shade(\n"
            "    constant cove_ps4_gpu_uniforms_t &u [[buffer(0)]],\n"
            "    device const cove_param_step_t *param_steps [[buffer(1)]],\n"
            "    device uchar *out_pixels [[buffer(2)]],\n"
            "    uint2 gid [[thread_position_in_grid]])\n"
            "{\n"
            "  if (gid.x >= u.width || gid.y >= u.height) return;\n"
            "  uint ss = u.supersample;\n"
            "  float inv_ss = 1.0f / float(ss);\n"
            "  float acc_r = 0.0f, acc_g = 0.0f, acc_b = 0.0f;\n"
            "  uint covered = 0u;\n"
            "  for (uint sy = 0u; sy < ss; sy++) {\n"
            "    float py = float(gid.y) + (float(sy) + 0.5f) * inv_ss;\n"
            "    for (uint sx = 0u; sx < ss; sx++) {\n"
            "      float px = float(gid.x) + (float(sx) + 0.5f) * inv_ss;\n"
            "      float du = dd_affine(u.inv_a_hi, u.inv_a_lo, px, u.inv_c_hi, u.inv_c_lo, py, u.inv_e_hi, u.inv_e_lo);\n"
            "      float dv = dd_affine(u.inv_b_hi, u.inv_b_lo, px, u.inv_d_hi, u.inv_d_lo, py, u.inv_f_hi, u.inv_f_lo);\n"
            "      if (u.clip_to_domain != 0u && (du < u.shade_dom[0] || du > u.shade_dom[1] || dv < u.shade_dom[2] || dv > u.shade_dom[3])) {\n"
            "        if (u.use_bg != 0u) { acc_r += float(u.bg_r) / 255.0f; acc_g += float(u.bg_g) / 255.0f; acc_b += float(u.bg_b) / 255.0f; covered++; }\n"
            "        continue;\n"
            "      }\n");
        for (uint32_t i = 0; i < reg_cnt; i++) sb_printf(&sb, "      uint r%u = 0u;\n", i);
        sb_printf(&sb,
            "      r0 = as_type<uint>(ps_san(clamp(du, u.fn_dom[0], u.fn_dom[1])));\n"
            "      if (u.m >= 2u) r1 = as_type<uint>(ps_san(clamp(dv, u.fn_dom[2], u.fn_dom[3])));\n");
        emit_msl_range(&sb, prog, 0, main_end, disable_cycle_accel);
        emit_msl_color_accum(&sb, prog, "");
        sb_printf(&sb,
            "    }\n"
            "  }\n"
            "  if (covered == 0u) return;\n"
            "  float norm = 1.0f / float(covered);\n"
            "  uint off = gid.y * u.stride_bytes + gid.x * u.pix_format;\n"
            "  out_pixels[off + 0u] = uchar(clamp(acc_r * norm * 255.0f + 0.5f, 0.0f, 255.0f));\n"
            "  out_pixels[off + 1u] = uchar(clamp(acc_g * norm * 255.0f + 0.5f, 0.0f, 255.0f));\n"
            "  out_pixels[off + 2u] = uchar(clamp(acc_b * norm * 255.0f + 0.5f, 0.0f, 255.0f));\n"
            "  if (u.pix_format == 4u) out_pixels[off + 3u] = 255u;\n"
            "}\n");
    }

    if (sb.err) { free(sb.buf); return NULL; }
    return sb.buf;
}
