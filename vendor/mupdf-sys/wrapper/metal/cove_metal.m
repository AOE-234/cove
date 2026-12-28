#import <Foundation/Foundation.h>
#import <Metal/Metal.h>
#import <dispatch/dispatch.h>

#include "cove_metal.h"
#include "cove_metal_ps4_internal.h"
#include "cove_kernels_metallib.h"

#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

/* ============================================================================
 * Pre-Initialized Metal State, Shared UMA Buffer Pool & In-Memory JIT Cache
 * ============================================================================ */

#define COVE_POOL_SLOTS 16
#define COVE_JIT_CACHE_SLOTS 32
#define COVE_SHARED_ALLOC_SLOTS 64

typedef struct {
    void         *ptr;
    id<MTLBuffer> buf;
    size_t        bytes;
} cove_shared_alloc_t;

typedef struct {
    id<MTLBuffer> buf;
    size_t        cap;
} cove_buf_slot_t;

typedef struct {
    uint64_t                    hash;
    int                         mode_points;
    int                         disable_cycle_accel;
    int                         is_vec4;
    id<MTLComputePipelineState> pso;
    uint64_t                    last_use;
} cove_jit_entry_t;

typedef struct {
    pthread_mutex_t             lock;
    int                         initialized;
    int                         available;
    id<MTLDevice>               device;
    id<MTLCommandQueue>         queue;
    id<MTLLibrary>              library;

    /* Precompiled pipelines from embedded cove_kernels.metallib */
    id<MTLComputePipelineState> pso_ps4_shade_fast16;
    id<MTLComputePipelineState> pso_ps4_shade_full64;
    id<MTLComputePipelineState> pso_ps4_points_full64;

    id<MTLComputePipelineState> pso_hair_prep;
    id<MTLComputePipelineState> pso_hair_count;
    id<MTLComputePipelineState> pso_hair_vprefix;
    id<MTLComputePipelineState> pso_hair_hprefix;
    id<MTLComputePipelineState> pso_hair_scatter;
    id<MTLComputePipelineState> pso_hair_raster;

    id<MTLComputePipelineState> pso_tile_prefix_sum;
    id<MTLComputePipelineState> pso_lattice_top;

    /* Reusable MTLResourceStorageModeShared buffers (zero per-call allocation) */
    cove_buf_slot_t             pool[COVE_POOL_SLOTS];

    /* Cove caches pipelines in memory. macOS manages its own com.apple.metal cache. */
    cove_jit_entry_t            jit_cache[COVE_JIT_CACHE_SLOTS];
    uint64_t                    jit_clock;

    /* Zero-copy user-allocated shared UMA buffers */
    cove_shared_alloc_t         shared_allocs[COVE_SHARED_ALLOC_SLOTS];
    size_t                      page_size;
} cove_metal_ctx_t;

static cove_metal_ctx_t g_ctx = {
    .lock = PTHREAD_MUTEX_INITIALIZER,
    .initialized = 0,
    .available = 0
};

static id<MTLComputePipelineState> make_pso(id<MTLDevice> dev, id<MTLLibrary> lib, NSString *name) {
    id<MTLFunction> fn = [lib newFunctionWithName:name];
    if (!fn) return nil;
    NSError *err = nil;
    id<MTLComputePipelineState> pso = [dev newComputePipelineStateWithFunction:fn error:&err];
    if (pso.maxTotalThreadsPerThreadgroup < 256 || pso.threadExecutionWidth != 32) return nil;
    return pso;
}

static size_t round_up_4k(size_t n) {
    if (n < 4096) return 4096;
    return (n + 4095u) & ~(size_t)4095u;
}

static id<MTLBuffer> pool_get(int slot, size_t min_bytes) {
    if (slot < 0 || slot >= COVE_POOL_SLOTS) return nil;
    size_t want = round_up_4k(min_bytes);
    if (g_ctx.pool[slot].buf && g_ctx.pool[slot].cap >= want) {
        return g_ctx.pool[slot].buf;
    }
    size_t alloc_sz = g_ctx.pool[slot].cap ? g_ctx.pool[slot].cap * 2 : want;
    if (alloc_sz < want) alloc_sz = want;
    alloc_sz = round_up_4k(alloc_sz);
    id<MTLBuffer> nb = [g_ctx.device newBufferWithLength:alloc_sz options:MTLResourceStorageModeShared];
    if (!nb) return nil;
    g_ctx.pool[slot].buf = nb;
    g_ctx.pool[slot].cap = alloc_sz;
    return nb;
}

static id<MTLBuffer> find_shared_alloc_locked(const void *ptr, size_t min_bytes) {
    if (!ptr) return nil;
    for (int i = 0; i < COVE_SHARED_ALLOC_SLOTS; i++) {
        if (g_ctx.shared_allocs[i].ptr == ptr && g_ctx.shared_allocs[i].bytes >= min_bytes) {
            return g_ctx.shared_allocs[i].buf;
        }
    }
    return nil;
}

/* Wrap caller buffer zero-copy if allocated via cove_metal_alloc_shared or page-aligned/sized,
 * else use pooled shared buffer. */
static id<MTLBuffer> wrap_or_pool_output(int slot, uint8_t *ptr, size_t bytes, int need_preload, int *out_is_nocopy) {
    *out_is_nocopy = 0;
    id<MTLBuffer> owned = find_shared_alloc_locked(ptr, bytes);
    if (owned) {
        *out_is_nocopy = 1;
        return owned;
    }
    size_t pg = g_ctx.page_size ? g_ctx.page_size : 16384u;
    if (ptr && (((uintptr_t)ptr & (pg - 1u)) == 0u) && ((bytes & (pg - 1u)) == 0u) && bytes > 0) {
        id<MTLBuffer> b = [g_ctx.device newBufferWithBytesNoCopy:ptr
                                                          length:bytes
                                                         options:MTLResourceStorageModeShared
                                                     deallocator:nil];
        if (b) {
            *out_is_nocopy = 1;
            return b;
        }
    }
    id<MTLBuffer> b = pool_get(slot, bytes);
    if (b && need_preload && ptr && bytes > 0) {
        memcpy([b contents], ptr, bytes);
    }
    return b;
}

static id<MTLBuffer> wrap_or_pool_input(int slot, const void *ptr, size_t bytes) {
    if (bytes == 0) return pool_get(slot, 4096);
    id<MTLBuffer> owned = find_shared_alloc_locked(ptr, bytes);
    if (owned) return owned;
    size_t pg = g_ctx.page_size ? g_ctx.page_size : 16384u;
    if (ptr && ((uintptr_t)ptr & (pg - 1u)) == 0u) {
        /* The rest of the last page can be read too, and nobody does. */
        id<MTLBuffer> b = [g_ctx.device newBufferWithBytesNoCopy:(void *)ptr
                                                          length:(bytes + pg - 1u) & ~(pg - 1u)
                                                         options:MTLResourceStorageModeShared
                                                     deallocator:nil];
        if (b) return b;
    }
    id<MTLBuffer> b = pool_get(slot, bytes);
    if (b && ptr) memcpy([b contents], ptr, bytes);
    return b;
}

int cove_metal_init(void) {
    pthread_mutex_lock(&g_ctx.lock);
    if (g_ctx.initialized) {
        int ok = g_ctx.available;
        pthread_mutex_unlock(&g_ctx.lock);
        return ok;
    }
    g_ctx.initialized = 1;
    g_ctx.available = 0;

    @autoreleasepool {
        id<MTLDevice> dev = MTLCreateSystemDefaultDevice();
        if (!dev) {
            pthread_mutex_unlock(&g_ctx.lock);
            return 0;
        }
        id<MTLCommandQueue> q = [dev newCommandQueue];
        if (!q) {
            pthread_mutex_unlock(&g_ctx.lock);
            return 0;
        }

        /* Load the embedded library without creating a shader file. */
        dispatch_data_t data = dispatch_data_create(
            cove_kernels_metallib,
            (size_t)cove_kernels_metallib_len,
            NULL,
            DISPATCH_DATA_DESTRUCTOR_DEFAULT);
        NSError *err = nil;
        id<MTLLibrary> lib = [dev newLibraryWithData:data error:&err];
        if (!lib) {
            pthread_mutex_unlock(&g_ctx.lock);
            return 0;
        }

        g_ctx.device = dev;
        g_ctx.queue = q;
        g_ctx.library = lib;
        g_ctx.page_size = (size_t)getpagesize();

        g_ctx.pso_ps4_shade_fast16  = make_pso(dev, lib, @"ps4_eval_shade_fast16");
        g_ctx.pso_ps4_shade_full64  = make_pso(dev, lib, @"ps4_eval_shade_full64");
        g_ctx.pso_ps4_points_full64 = make_pso(dev, lib, @"ps4_eval_points_full64");

        g_ctx.pso_hair_prep         = make_pso(dev, lib, @"hairlines_prep_edges");
        g_ctx.pso_hair_count        = make_pso(dev, lib, @"hairlines_tile_count");
        g_ctx.pso_hair_vprefix      = make_pso(dev, lib, @"hairlines_backdrop_vprefix");
        g_ctx.pso_hair_hprefix      = make_pso(dev, lib, @"hairlines_backdrop_hprefix");
        g_ctx.pso_hair_scatter      = make_pso(dev, lib, @"hairlines_tile_scatter");
        g_ctx.pso_hair_raster       = make_pso(dev, lib, @"hairlines_raster_tile");

        g_ctx.pso_tile_prefix_sum   = make_pso(dev, lib, @"tile_prefix_sum");
        g_ctx.pso_lattice_top       = make_pso(dev, lib, @"lattice_top");

        if (!g_ctx.pso_ps4_shade_fast16 || !g_ctx.pso_ps4_shade_full64 || !g_ctx.pso_ps4_points_full64 ||
            !g_ctx.pso_hair_prep || !g_ctx.pso_hair_count || !g_ctx.pso_hair_vprefix ||
            !g_ctx.pso_hair_hprefix || !g_ctx.pso_hair_scatter || !g_ctx.pso_hair_raster ||
            !g_ctx.pso_tile_prefix_sum || !g_ctx.pso_lattice_top) {
            pthread_mutex_unlock(&g_ctx.lock);
            return 0;
        }

        /* Pre-warm primary output pool buffer (16 MB covers 2000x2000 RGBA8) */
        pool_get(0, 16u * 1024u * 1024u);
        pool_get(1, 16u * 1024u * 1024u);
        g_ctx.available = 1;
    }

    pthread_mutex_unlock(&g_ctx.lock);
    return 1;
}

void cove_metal_shutdown(void) {
    pthread_mutex_lock(&g_ctx.lock);
    @autoreleasepool {
        for (int i = 0; i < COVE_POOL_SLOTS; i++) {
            g_ctx.pool[i].buf = nil;
            g_ctx.pool[i].cap = 0;
        }
        for (int i = 0; i < COVE_JIT_CACHE_SLOTS; i++) {
            g_ctx.jit_cache[i].pso = nil;
            g_ctx.jit_cache[i].hash = 0;
        }
        for (int i = 0; i < COVE_SHARED_ALLOC_SLOTS; i++) {
            g_ctx.shared_allocs[i].buf = nil;
            g_ctx.shared_allocs[i].ptr = NULL;
            g_ctx.shared_allocs[i].bytes = 0;
        }
        g_ctx.pso_ps4_shade_fast16 = nil;
        g_ctx.pso_ps4_shade_full64 = nil;
        g_ctx.pso_ps4_points_full64 = nil;
        g_ctx.pso_hair_prep = nil;
        g_ctx.pso_hair_count = nil;
        g_ctx.pso_hair_vprefix = nil;
        g_ctx.pso_hair_hprefix = nil;
        g_ctx.pso_hair_scatter = nil;
        g_ctx.pso_hair_raster = nil;
        g_ctx.pso_tile_prefix_sum = nil;
        g_ctx.pso_lattice_top = nil;
        g_ctx.library = nil;
        g_ctx.queue = nil;
        g_ctx.device = nil;
        g_ctx.initialized = 0;
        g_ctx.available = 0;
    }
    pthread_mutex_unlock(&g_ctx.lock);
}

int cove_metal_device_info(char *name_buf, size_t name_cap, uint32_t *has_unified_mem) {
    if (!g_ctx.initialized) cove_metal_init();
    pthread_mutex_lock(&g_ctx.lock);
    if (!g_ctx.available) {
        pthread_mutex_unlock(&g_ctx.lock);
        return 0;
    }
    @autoreleasepool {
        if (name_buf && name_cap > 0) {
            const char *s = [[g_ctx.device name] UTF8String];
            snprintf(name_buf, name_cap, "%s", s ? s : "Unknown");
        }
        if (has_unified_mem) {
            *has_unified_mem = [g_ctx.device hasUnifiedMemory] ? 1u : 0u;
        }
    }
    pthread_mutex_unlock(&g_ctx.lock);
    return 1;
}

void *cove_metal_alloc_shared(size_t bytes) {
    if (bytes == 0) bytes = 64;
    if (!g_ctx.initialized && !cove_metal_init()) return malloc(bytes);
    pthread_mutex_lock(&g_ctx.lock);
    if (!g_ctx.available) {
        pthread_mutex_unlock(&g_ctx.lock);
        return malloc(bytes);
    }
    void *result = NULL;
    @autoreleasepool {
        int slot = -1;
        for (int i = 0; i < COVE_SHARED_ALLOC_SLOTS; i++) {
            if (!g_ctx.shared_allocs[i].ptr) { slot = i; break; }
        }
        if (slot >= 0) {
            size_t len = round_up_4k(bytes);
            id<MTLBuffer> b = [g_ctx.device newBufferWithLength:len options:MTLResourceStorageModeShared];
            if (b) {
                result = [b contents];
                g_ctx.shared_allocs[slot].ptr = result;
                g_ctx.shared_allocs[slot].buf = b;
                g_ctx.shared_allocs[slot].bytes = bytes;
            }
        }
    }
    pthread_mutex_unlock(&g_ctx.lock);
    return result ? result : malloc(bytes);
}

void cove_metal_free_shared(void *ptr) {
    if (!ptr) return;
    pthread_mutex_lock(&g_ctx.lock);
    int found = 0;
    @autoreleasepool {
        for (int i = 0; i < COVE_SHARED_ALLOC_SLOTS; i++) {
            if (g_ctx.shared_allocs[i].ptr == ptr) {
                g_ctx.shared_allocs[i].buf = nil;
                g_ctx.shared_allocs[i].ptr = NULL;
                g_ctx.shared_allocs[i].bytes = 0;
                found = 1;
                break;
            }
        }
    }
    pthread_mutex_unlock(&g_ctx.lock);
    if (!found) free(ptr);
}

static void split_double(double d, float *hi, float *lo) {
    float h = (float)d;
    float l = (float)(d - (double)h);
    *hi = h;
    *lo = l;
}

/* ============================================================================
 * Engine 1: PS4 Runtime MSL Pipeline Compiler (In-Memory Cache, Zero Disk I/O)
 * ============================================================================ */

static id<MTLComputePipelineState> get_or_compile_ps4_jit_locked(
    const cove_ps4_program_t *prog,
    int                       mode_points,
    int                       disable_cycle_accel,
    int                       bypass_cache,
    int                      *out_is_vec4)
{
    if (out_is_vec4) *out_is_vec4 = 0;
    if (!bypass_cache) {
        for (int i = 0; i < COVE_JIT_CACHE_SLOTS; i++) {
            if (g_ctx.jit_cache[i].pso &&
                g_ctx.jit_cache[i].hash == prog->ir_hash &&
                g_ctx.jit_cache[i].mode_points == mode_points &&
                g_ctx.jit_cache[i].disable_cycle_accel == disable_cycle_accel) {
                g_ctx.jit_cache[i].last_use = ++g_ctx.jit_clock;
                if (out_is_vec4) *out_is_vec4 = g_ctx.jit_cache[i].is_vec4;
                return g_ctx.jit_cache[i].pso;
            }
        }
    }

    int is_vec4 = 0;
    char *msl = cove_ps4_generate_msl(prog, mode_points, disable_cycle_accel, &is_vec4);
    if (!msl) return nil;

    NSString *src = [NSString stringWithUTF8String:msl];
    free(msl);
    if (!src) return nil;

    MTLCompileOptions *opts = [[MTLCompileOptions alloc] init];
    /* @available would need a part of clang's own library that Rust does not link. */
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wunguarded-availability-new"
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
    if ([opts respondsToSelector:@selector(setMathFloatingPointFunctions:)]) { /* macOS 15 */
        opts.mathMode = MTLMathModeSafe;
        opts.mathFloatingPointFunctions = MTLMathFloatingPointFunctionsPrecise;
    } else {
        opts.fastMathEnabled = NO;
    }
#pragma clang diagnostic pop
    opts.languageVersion = MTLLanguageVersion2_4;

    NSError *err = nil;
    id<MTLLibrary> lib = [g_ctx.device newLibraryWithSource:src options:opts error:&err];
    if (!lib) return nil;

    NSString *fnName = mode_points ? @"ps4_jit_points" : @"ps4_jit_shade";
    id<MTLComputePipelineState> pso = make_pso(g_ctx.device, lib, fnName);
    if (!pso) return nil;

    if (out_is_vec4) *out_is_vec4 = is_vec4;
    if (!bypass_cache) {
        int slot = 0;
        uint64_t oldest = UINT64_MAX;
        for (int i = 0; i < COVE_JIT_CACHE_SLOTS; i++) {
            if (!g_ctx.jit_cache[i].pso) { slot = i; break; }
            if (g_ctx.jit_cache[i].last_use < oldest) {
                oldest = g_ctx.jit_cache[i].last_use;
                slot = i;
            }
        }
        g_ctx.jit_cache[slot].hash = prog->ir_hash;
        g_ctx.jit_cache[slot].mode_points = mode_points;
        g_ctx.jit_cache[slot].disable_cycle_accel = disable_cycle_accel;
        g_ctx.jit_cache[slot].is_vec4 = is_vec4;
        g_ctx.jit_cache[slot].pso = pso;
        g_ctx.jit_cache[slot].last_use = ++g_ctx.jit_clock;
    }
    return pso;
}

/* Cost-model selector for COVE_PS4_MODE_AUTO (proven by shootout):
 * - Precompiled bytecode kernel has ~0 ms startup latency and wins for small/medium shaders
 *   (< 1,000 ops/pixel or small regions < 100k samples).
 * - Runtime MSL codegen pays ~15-20 ms cold compile once (cached in RAM), then executes
 *   15x-35x faster than bytecode on heavy iterative / rolled / table-driven shaders! */
static int should_use_jit_msl(const cove_ps4_program_t *prog, uint64_t total_samples, int disable_cycle_accel) {
    (void)disable_cycle_accel;
    if (total_samples < 65536ULL) return 0;
    if (prog->param_loop_count > 0 && prog->param_step_count >= 128u) return 1;
    if (prog->estimated_ops_per_pixel >= 1000ULL) return 1;
    return 0;
}

/* Keep oversized programs on the CPU, even in forced JIT or bytecode mode. */
#define COVE_MAX_GPU_INSTRUCTIONS 10000u

int cove_metal_eval_ps4_shading(
    const cove_ps4_program_t      *prog,
    const cove_metal_ps4_params_t *params,
    uint8_t                       *out_pixels)
{
    if (!prog || prog->inst_count > COVE_MAX_GPU_INSTRUCTIONS || !params || !out_pixels) return 0;
    if (params->width == 0 || params->height == 0) return 1;
    if (params->pix_format != COVE_PIX_RGB24 && params->pix_format != COVE_PIX_RGBA8) return 0;
    if (params->stride_bytes < params->width * (uint32_t)params->pix_format) return 0;
    uint32_t ss = params->supersample ? params->supersample : 1u;
    if (ss != 1u && ss != 2u && ss != 4u) return 0;

    if (!g_ctx.initialized && !cove_metal_init()) return 0;

    pthread_mutex_lock(&g_ctx.lock);
    if (!g_ctx.available) {
        pthread_mutex_unlock(&g_ctx.lock);
        return 0;
    }

    int rc = 0, again = 0;
    @autoreleasepool {
        size_t out_bytes = (size_t)params->height * (size_t)params->stride_bytes;
        int out_nocopy = 0;
        int need_preload = (params->clip_to_domain && !params->use_bg) ? 1 : 0;
        id<MTLBuffer> outBuf = wrap_or_pool_output(0, out_pixels, out_bytes, need_preload, &out_nocopy);
        if (!outBuf) { pthread_mutex_unlock(&g_ctx.lock); return -1; }

        cove_ps4_gpu_uniforms_t u;
        memset(&u, 0, sizeof(u));
        u.width = params->width;
        u.height = params->height;
        u.stride_bytes = params->stride_bytes;
        u.pix_format = (uint32_t)params->pix_format;
        u.colorspace = (uint32_t)params->colorspace;
        u.supersample = ss;
        u.m = (uint32_t)prog->m;
        u.n = (uint32_t)prog->n;
        u.inst_count = prog->inst_count;
        u.max_regs = prog->max_regs;
        u.clip_to_domain = params->clip_to_domain;
        u.use_bg = params->use_bg;
        u.bg_r = params->bg_rgb[0];
        u.bg_g = params->bg_rgb[1];
        u.bg_b = params->bg_rgb[2];
        u.disable_cycle_accel = params->disable_cycle_accel;
        split_double(params->inv_mat[0], &u.inv_a_hi, &u.inv_a_lo);
        split_double(params->inv_mat[1], &u.inv_b_hi, &u.inv_b_lo);
        split_double(params->inv_mat[2], &u.inv_c_hi, &u.inv_c_lo);
        split_double(params->inv_mat[3], &u.inv_d_hi, &u.inv_d_lo);
        split_double(params->inv_mat[4], &u.inv_e_hi, &u.inv_e_lo);
        split_double(params->inv_mat[5], &u.inv_f_hi, &u.inv_f_lo);
        memcpy(u.shade_dom, params->domain, sizeof(u.shade_dom));
        memcpy(u.fn_dom, prog->domain, sizeof(u.fn_dom));
        memcpy(u.fn_rng, prog->range, sizeof(u.fn_rng));
        memcpy(u.out_regs, prog->out_regs, sizeof(u.out_regs));

        uint64_t total_samples = (uint64_t)params->width * params->height * ss * ss;
        int use_jit = 0;
        if (params->mode == COVE_PS4_MODE_JIT_MSL) use_jit = 1;
        else if (params->mode == COVE_PS4_MODE_AUTO)
            use_jit = should_use_jit_msl(prog, total_samples, params->disable_cycle_accel);

        /* The steps, the packed ones, and whether a pixel began outside their ranges. */
        const size_t stepBytes = (size_t)prog->param_step_count * sizeof(cove_param_step_t);
        const size_t outsideAt = stepBytes + (size_t)prog->param_step_count * sizeof(uint32_t);
        id<MTLBuffer> pstepBuf = pool_get(4, outsideAt + 64);
        if (!pstepBuf) { pthread_mutex_unlock(&g_ctx.lock); return -1; }
        uint32_t *outside = (uint32_t *)((char *)[pstepBuf contents] + outsideAt);
        *outside = 0;
        if (stepBytes > 0) memcpy([pstepBuf contents], prog->param_steps, stepBytes);
        if (prog->packed_steps) memcpy((char *)[pstepBuf contents] + stepBytes, prog->packed_steps, outsideAt - stepBytes);

        id<MTLComputePipelineState> pso = nil;
        int jit_vec4 = 0;
        if (use_jit) {
            pso = get_or_compile_ps4_jit_locked(prog, 0, params->disable_cycle_accel, params->bypass_jit_cache, &jit_vec4);
            if (!pso) use_jit = 0; /* Clean fallback to precompiled bytecode kernel! */
        }

        id<MTLCommandBuffer> cmd = [g_ctx.queue commandBuffer];
        id<MTLComputeCommandEncoder> enc = [cmd computeCommandEncoder];

        if (use_jit) {
            [enc setComputePipelineState:pso];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:pstepBuf offset:0 atIndex:1];
            [enc setBuffer:outBuf offset:0 atIndex:2];
            [enc setBuffer:pstepBuf offset:outsideAt atIndex:3];
        } else {
            id<MTLBuffer> instBuf  = pool_get(1, (size_t)prog->inst_count * sizeof(cove_ir_inst_t));
            id<MTLBuffer> metaBuf  = pool_get(2, prog->loop_meta_count > 0 ?
                                              (size_t)prog->loop_meta_count * sizeof(cove_loop_meta_t) : 64);
            id<MTLBuffer> ploopBuf = pool_get(3, prog->param_loop_count > 0 ?
                                              (size_t)prog->param_loop_count * sizeof(cove_param_loop_meta_t) : 64);
            if (!instBuf || !metaBuf || !ploopBuf) {
                [enc endEncoding];
                pthread_mutex_unlock(&g_ctx.lock);
                return -1;
            }
            memcpy([instBuf contents], prog->insts, (size_t)prog->inst_count * sizeof(cove_ir_inst_t));
            if (prog->loop_meta_count > 0)
                memcpy([metaBuf contents], prog->loop_metas, (size_t)prog->loop_meta_count * sizeof(cove_loop_meta_t));
            if (prog->param_loop_count > 0)
                memcpy([ploopBuf contents], prog->param_loops, (size_t)prog->param_loop_count * sizeof(cove_param_loop_meta_t));

            pso = (prog->max_regs <= COVE_PS4_FAST_REGS) ? g_ctx.pso_ps4_shade_fast16 : g_ctx.pso_ps4_shade_full64;
            [enc setComputePipelineState:pso];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:instBuf offset:0 atIndex:1];
            [enc setBuffer:metaBuf offset:0 atIndex:2];
            [enc setBuffer:ploopBuf offset:0 atIndex:3];
            [enc setBuffer:pstepBuf offset:0 atIndex:4];
            [enc setBuffer:outBuf offset:0 atIndex:5];
        }

        if (use_jit) {
            uint32_t gw = jit_vec4 ? (params->width + (uint32_t)jit_vec4 - 1u) / (uint32_t)jit_vec4 : params->width;
            MTLSize grid = MTLSizeMake(gw, params->height, 1);
            [enc dispatchThreads:grid threadsPerThreadgroup:MTLSizeMake(16, 16, 1)];
        } else {
            MTLSize grid = MTLSizeMake(params->width, params->height, 1);
            [enc dispatchThreads:grid threadsPerThreadgroup:MTLSizeMake(16, 16, 1)];
        }
        [enc endEncoding];

        [cmd commit];
        [cmd waitUntilCompleted];

        if ([cmd status] == MTLCommandBufferStatusCompleted) {
            if (!out_nocopy) memcpy(out_pixels, [outBuf contents], out_bytes);
            rc = 1;
            again = *outside != 0;
        } else {
            rc = -1;
        }
    }

    pthread_mutex_unlock(&g_ctx.lock);
    if (again) {
        cove_ps4_program_t plain = *prog;
        plain.ranges.count = 0;
        plain.ir_hash = ~prog->ir_hash;
        return cove_metal_eval_ps4_shading(&plain, params, out_pixels);
    }
    return rc;
}

int cove_metal_eval_ps4_points(
    const cove_ps4_program_t *prog,
    const float              *inputs,
    float                    *outputs,
    uint32_t                  count,
    cove_ps4_exec_mode_t      mode)
{
    if (!prog || prog->inst_count > COVE_MAX_GPU_INSTRUCTIONS || !inputs || !outputs) return 0;
    if (count == 0) return 1;
    if (!g_ctx.initialized && !cove_metal_init()) return 0;

    pthread_mutex_lock(&g_ctx.lock);
    if (!g_ctx.available) { pthread_mutex_unlock(&g_ctx.lock); return 0; }

    int rc = 0;
    @autoreleasepool {
        size_t in_bytes  = (size_t)count * (size_t)prog->m * sizeof(float);
        size_t out_bytes = (size_t)count * (size_t)prog->n * sizeof(float);
        id<MTLBuffer> inBuf  = wrap_or_pool_input(5, inputs, in_bytes);
        id<MTLBuffer> outBuf = pool_get(6, out_bytes);
        id<MTLBuffer> pstepBuf = pool_get(4, prog->param_step_count > 0 ?
                                          (size_t)prog->param_step_count * sizeof(cove_param_step_t) : 64);
        if (!inBuf || !outBuf || !pstepBuf) { pthread_mutex_unlock(&g_ctx.lock); return -1; }
        if (prog->param_step_count > 0)
            memcpy([pstepBuf contents], prog->param_steps, (size_t)prog->param_step_count * sizeof(cove_param_step_t));

        cove_ps4_gpu_uniforms_t u;
        memset(&u, 0, sizeof(u));
        u.width = count;
        u.m = (uint32_t)prog->m;
        u.n = (uint32_t)prog->n;
        u.inst_count = prog->inst_count;
        u.max_regs = prog->max_regs;
        memcpy(u.fn_dom, prog->domain, sizeof(u.fn_dom));
        memcpy(u.fn_rng, prog->range, sizeof(u.fn_rng));
        memcpy(u.out_regs, prog->out_regs, sizeof(u.out_regs));

        int use_jit = (mode == COVE_PS4_MODE_JIT_MSL) ||
                      (mode == COVE_PS4_MODE_AUTO && should_use_jit_msl(prog, count, 0));
        id<MTLComputePipelineState> pso = nil;
        if (use_jit) {
            pso = get_or_compile_ps4_jit_locked(prog, 1, 0, 0, NULL);
            if (!pso) use_jit = 0;
        }

        id<MTLCommandBuffer> cmd = [g_ctx.queue commandBuffer];
        id<MTLComputeCommandEncoder> enc = [cmd computeCommandEncoder];

        if (use_jit) {
            [enc setComputePipelineState:pso];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:pstepBuf offset:0 atIndex:1];
            [enc setBuffer:inBuf offset:0 atIndex:2];
            [enc setBuffer:outBuf offset:0 atIndex:3];
        } else {
            id<MTLBuffer> instBuf  = pool_get(1, (size_t)prog->inst_count * sizeof(cove_ir_inst_t));
            id<MTLBuffer> metaBuf  = pool_get(2, prog->loop_meta_count > 0 ?
                                              (size_t)prog->loop_meta_count * sizeof(cove_loop_meta_t) : 64);
            id<MTLBuffer> ploopBuf = pool_get(3, prog->param_loop_count > 0 ?
                                              (size_t)prog->param_loop_count * sizeof(cove_param_loop_meta_t) : 64);
            if (!instBuf || !metaBuf || !ploopBuf) {
                [enc endEncoding];
                pthread_mutex_unlock(&g_ctx.lock);
                return -1;
            }
            memcpy([instBuf contents], prog->insts, (size_t)prog->inst_count * sizeof(cove_ir_inst_t));
            if (prog->loop_meta_count > 0)
                memcpy([metaBuf contents], prog->loop_metas, (size_t)prog->loop_meta_count * sizeof(cove_loop_meta_t));
            if (prog->param_loop_count > 0)
                memcpy([ploopBuf contents], prog->param_loops, (size_t)prog->param_loop_count * sizeof(cove_param_loop_meta_t));

            [enc setComputePipelineState:g_ctx.pso_ps4_points_full64];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:instBuf offset:0 atIndex:1];
            [enc setBuffer:metaBuf offset:0 atIndex:2];
            [enc setBuffer:ploopBuf offset:0 atIndex:3];
            [enc setBuffer:pstepBuf offset:0 atIndex:4];
            [enc setBuffer:inBuf offset:0 atIndex:5];
            [enc setBuffer:outBuf offset:0 atIndex:6];
        }

        if (use_jit) {
            [enc dispatchThreadgroups:MTLSizeMake((count + 255u) / 256u, 1, 1)
                threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
        } else {
            [enc dispatchThreads:MTLSizeMake(count, 1, 1) threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
        }
        [enc endEncoding];
        [cmd commit];
        [cmd waitUntilCompleted];
        if ([cmd status] == MTLCommandBufferStatusCompleted) {
            memcpy(outputs, [outBuf contents], out_bytes);
            rc = 1;
        } else {
            rc = -1;
        }
    }

    pthread_mutex_unlock(&g_ctx.lock);
    return rc;
}

/* ============================================================================
 * Engine 2A: How Much of Each Pixel a Crowded Path Covers
 * ============================================================================ */

int cove_metal_cover_path(
    const cove_metal_segment_t *segments,
    uint32_t                    segment_count,
    uint64_t                    crossings,
    uint32_t                    width,
    uint32_t                    height,
    int                         even_odd,
    uint32_t                    subrows,
    cove_metal_share_t         *shares)
{
    /* 16 bytes each. */
    if (!segments || !shares || segment_count == 0 || crossings > 96u * 1024u * 1024u) return 0;
    if (width == 0 || height == 0 || width > 8192 || height > 8192) return 0;
    subrows = (subrows == 8u) ? 8u : 16u;

    if (!g_ctx.initialized && !cove_metal_init()) return 0;

    pthread_mutex_lock(&g_ctx.lock);
    if (!g_ctx.available) { pthread_mutex_unlock(&g_ctx.lock); return 0; }

    int rc = 0;
    @autoreleasepool {
        uint32_t tiles_x = (width + 15u) >> 4;
        uint32_t tiles_y = (height + 7u) >> 3;
        uint32_t num_tiles = tiles_x * tiles_y;
        size_t out_bytes      = (size_t)width * height * sizeof(cove_metal_share_t);
        size_t seg_bytes      = (size_t)segment_count * sizeof(cove_metal_segment_t);
        size_t edge_bytes     = (size_t)segment_count * sizeof(cove_gpu_edge_t);
        size_t tcnt_bytes     = (size_t)(num_tiles + 1u) * sizeof(uint32_t);
        size_t backdrop_bytes = (size_t)tiles_x * (height * subrows + 1) * sizeof(int32_t);
        size_t area_bytes     = (size_t)tiles_x * (height + 2) * sizeof(int32_t);
        size_t bin_bytes      = (size_t)(crossings + 1u) * sizeof(cove_tile_edge_t);

        int out_nocopy = 0;
        id<MTLBuffer> outBuf      = wrap_or_pool_output(0, shares, out_bytes, 0, &out_nocopy);
        id<MTLBuffer> segBuf      = wrap_or_pool_input(1, segments, seg_bytes);
        id<MTLBuffer> edgeBuf     = pool_get(2, edge_bytes);
        id<MTLBuffer> tcntBuf     = pool_get(3, tcnt_bytes);
        id<MTLBuffer> toffBuf     = pool_get(4, tcnt_bytes);
        id<MTLBuffer> tcurBuf     = pool_get(5, tcnt_bytes);
        id<MTLBuffer> backdropBuf = pool_get(6, backdrop_bytes);
        id<MTLBuffer> binBuf      = pool_get(7, bin_bytes);
        id<MTLBuffer> ovfBuf      = pool_get(8, 64);
        id<MTLBuffer> areaBuf     = pool_get(9, area_bytes);

        if (!outBuf || !segBuf || !edgeBuf || !tcntBuf || !toffBuf || !tcurBuf || !backdropBuf || !binBuf || !ovfBuf || !areaBuf) {
            pthread_mutex_unlock(&g_ctx.lock);
            return -1;
        }
        *(uint32_t *)[ovfBuf contents] = 0u;

        cove_hairline_gpu_uniforms_t u;
        memset(&u, 0, sizeof(u));
        u.width = width;
        u.height = height;
        u.fill_rule = even_odd ? 1u : 0u;
        u.subrows = subrows;
        u.seg_count = segment_count;
        u.tiles_x = tiles_x;
        u.max_bin_entries = (uint32_t)crossings + 1u;

        id<MTLCommandBuffer> cmd = [g_ctx.queue commandBuffer];

        /* Zero tile_counts and backdrop_diff on GPU via fast Blit fillBuffer */
        id<MTLBlitCommandEncoder> blit = [cmd blitCommandEncoder];
        [blit fillBuffer:tcntBuf range:NSMakeRange(0, tcnt_bytes) value:0];
        [blit fillBuffer:backdropBuf range:NSMakeRange(0, backdrop_bytes) value:0];
        [blit fillBuffer:areaBuf range:NSMakeRange(0, area_bytes) value:0];
        [blit endEncoding];

        id<MTLComputeCommandEncoder> enc = [cmd computeCommandEncoder];

        if (segment_count > 0) {
            /* Pass 0: Prep oriented edges */
            [enc setComputePipelineState:g_ctx.pso_hair_prep];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:segBuf offset:0 atIndex:1];
            [enc setBuffer:edgeBuf offset:0 atIndex:2];
            [enc dispatchThreads:MTLSizeMake(segment_count, 1, 1) threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];

            /* Pass 1: Tile counts + 2D backdrop difference array */
            [enc setComputePipelineState:g_ctx.pso_hair_count];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:edgeBuf offset:0 atIndex:1];
            [enc setBuffer:tcntBuf offset:0 atIndex:2];
            [enc setBuffer:backdropBuf offset:0 atIndex:3];
            [enc setBuffer:areaBuf offset:0 atIndex:4];
            [enc dispatchThreads:MTLSizeMake(segment_count, 1, 1) threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];

            /* Pass 1B & 1C: 2D backdrop prefix sums */
            [enc setComputePipelineState:g_ctx.pso_hair_vprefix];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:backdropBuf offset:0 atIndex:1];
            [enc setBuffer:areaBuf offset:0 atIndex:2];
            [enc dispatchThreads:MTLSizeMake(tiles_x, 1, 1) threadsPerThreadgroup:MTLSizeMake(tiles_x < 64 ? tiles_x : 64, 1, 1)];

            uint32_t total_sr = height * subrows;
            [enc setComputePipelineState:g_ctx.pso_hair_hprefix];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:backdropBuf offset:0 atIndex:1];
            [enc setBuffer:areaBuf offset:0 atIndex:2];
            [enc dispatchThreads:MTLSizeMake(total_sr + height, 1, 1) threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
        }

        /* Exclusive prefix sum of tile_counts -> tile_offsets & tile_cursors */
        [enc setComputePipelineState:g_ctx.pso_tile_prefix_sum];
        [enc setBytes:&num_tiles length:sizeof(num_tiles) atIndex:0];
        [enc setBuffer:tcntBuf offset:0 atIndex:1];
        [enc setBuffer:toffBuf offset:0 atIndex:2];
        [enc setBuffer:tcurBuf offset:0 atIndex:3];
        [enc dispatchThreadgroups:MTLSizeMake(1, 1, 1) threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];

        if (segment_count > 0) {
            /* Pass 2: Scatter edge indices into tile bins */
            [enc setComputePipelineState:g_ctx.pso_hair_scatter];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:edgeBuf offset:0 atIndex:1];
            [enc setBuffer:tcurBuf offset:0 atIndex:2];
            [enc setBuffer:binBuf offset:0 atIndex:3];
            [enc setBuffer:ovfBuf offset:0 atIndex:4];
            [enc dispatchThreads:MTLSizeMake(segment_count, 1, 1) threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
        }

        /* Pass 3: Zero-sort, zero-overflow SIMD-prefix multi-row rasterizer!
         * Dispatched with (tiles_x, height) threadgroups = 16x better load balancing! */
        [enc setComputePipelineState:g_ctx.pso_hair_raster];
        [enc setBytes:&u length:sizeof(u) atIndex:0];
        [enc setBuffer:binBuf offset:0 atIndex:1];
        [enc setBuffer:toffBuf offset:0 atIndex:2];
        [enc setBuffer:backdropBuf offset:0 atIndex:3];
        [enc setBuffer:outBuf offset:0 atIndex:4];
        [enc setBuffer:areaBuf offset:0 atIndex:5];
        [enc dispatchThreadgroups:MTLSizeMake(tiles_x, height, 1)
            threadsPerThreadgroup:MTLSizeMake(256, 1, 1)];
        [enc endEncoding];

        [cmd commit];
        [cmd waitUntilCompleted];

        uint32_t ovf = *(uint32_t *)[ovfBuf contents];
        if ([cmd status] == MTLCommandBufferStatusCompleted && ovf == 0u) {
            if (!out_nocopy) memcpy(shares, [outBuf contents], out_bytes);
            rc = 1;
        } else if (ovf != 0u) {
            rc = 0;
        } else {
            rc = -1;
        }
    }

    pthread_mutex_unlock(&g_ctx.lock);
    return rc;
}

/* ============================================================================
 * Engine 3: Which Triangle of a Lattice Mesh Is on Top
 * ============================================================================ */

int cove_metal_lattice_top(const cove_metal_lattice_t *mesh, uint32_t w, uint32_t h, uint32_t *top)
{
    if (!mesh || !mesh->data || !top || mesh->rows < 2 || mesh->per_row < 2) return 0;
    if (!g_ctx.initialized && !cove_metal_init()) return 0;

    cove_lattice_uniforms_t u = { mesh->rows, mesh->per_row, mesh->stride, mesh->coordinate_bytes, w, h, { 0 }, { 0 } };
    for (int i = 0; i < 3; i++) {
        u.x[i] = (float)(mesh->x[i] * 256.0);
        u.y[i] = (float)(mesh->y[i] * 256.0);
    }
    const size_t bytes = (size_t)w * h * sizeof(uint32_t);
    int rc = -1;

    pthread_mutex_lock(&g_ctx.lock);
    @autoreleasepool {
        id<MTLBuffer> data = g_ctx.available ? wrap_or_pool_input(1, mesh->data, (size_t)mesh->rows * mesh->per_row * mesh->stride) : nil;
        /* The numbers, and whether a triangle was too large. */
        id<MTLBuffer> found = pool_get(0, bytes + 64);
        if (data && found) {
            uint32_t *too_large = (uint32_t *)((char *)[found contents] + bytes);
            memset([found contents], 0, bytes + sizeof(uint32_t));
            id<MTLCommandBuffer> cmd = [g_ctx.queue commandBuffer];
            id<MTLComputeCommandEncoder> enc = [cmd computeCommandEncoder];
            [enc setComputePipelineState:g_ctx.pso_lattice_top];
            [enc setBytes:&u length:sizeof(u) atIndex:0];
            [enc setBuffer:data offset:0 atIndex:1];
            [enc setBuffer:found offset:0 atIndex:2];
            [enc setBuffer:found offset:bytes atIndex:3];
            [enc dispatchThreads:MTLSizeMake(mesh->per_row - 1u, mesh->rows - 1u, 1) threadsPerThreadgroup:MTLSizeMake(32, 8, 1)];
            [enc endEncoding];
            [cmd commit];
            [cmd waitUntilCompleted];
            if ([cmd status] == MTLCommandBufferStatusCompleted) {
                rc = !*too_large;
                if (rc) memcpy(top, [found contents], bytes);
            }
        }
    }
    pthread_mutex_unlock(&g_ctx.lock);
    return rc;
}
