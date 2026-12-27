/* Cove: what libjpeg-turbo's own build would write here, for a Mac. */

#define BUILD  "Cove"
#define HIDDEN  __attribute__((visibility("hidden")))
#undef inline
#define INLINE  inline __attribute__((always_inline))
#define THREAD_LOCAL  __thread
#define PACKAGE_NAME  "libjpeg-turbo"
#define VERSION  "3.2.0"
#define SIZEOF_SIZE_T  8
#define HAVE_BUILTIN_CTZL
#define FALLTHROUGH  __attribute__((fallthrough));

#ifndef BITS_IN_JSAMPLE
#define BITS_IN_JSAMPLE  8
#endif

#undef C_ARITH_CODING_SUPPORTED
#undef D_ARITH_CODING_SUPPORTED
#undef WITH_SIMD

#if BITS_IN_JSAMPLE == 8
#define C_ARITH_CODING_SUPPORTED 1
#define D_ARITH_CODING_SUPPORTED 1
#ifdef __aarch64__
#define WITH_SIMD 1
#define SIMD_ARCHITECTURE  ARM64
#endif
#endif
