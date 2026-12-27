//! Compiles MuPDF, the libraries it brings and `wrapper` into one library, and
//! writes the Rust side of their headers.

use std::path::PathBuf;
use std::{env, fs};

/// What MuPDF can do and Cove never asks of it: 1 keeps it, 0 leaves it out.
/// Only a PDF opens. The HTML engine draws the styled text of text boxes.
const FEATURES: [(&str, &str); 20] = [
    ("FZ_ENABLE_HTML_ENGINE", "1"),
    ("FZ_ENABLE_XPS", "0"),
    ("FZ_ENABLE_SVG", "0"),
    ("FZ_ENABLE_CBZ", "0"),
    ("FZ_ENABLE_IMG", "0"),
    ("FZ_ENABLE_HTML", "0"),
    ("FZ_ENABLE_EPUB", "0"),
    ("FZ_ENABLE_FB2", "0"),
    ("FZ_ENABLE_MOBI", "0"),
    ("FZ_ENABLE_OFFICE", "0"),
    ("FZ_ENABLE_TXT", "0"),
    ("FZ_ENABLE_JS", "0"),
    ("FZ_ENABLE_BROTLI", "0"),
    ("FZ_ENABLE_BARCODE", "0"),
    ("FZ_ENABLE_HYPHEN", "0"),
    ("FZ_ENABLE_DOCX_OUTPUT", "0"),
    // Leaves out every font but the ones each PDF reader has.
    ("TOFU", "1"),
    ("TOFU_CJK", "1"),
    ("ARCH_HAS_SSE", "0"),
    ("ARCH_HAS_NEON", "0"),
];

/// The files that include the rest of FreeType.
const FREETYPE: [&str; 22] = [
    "base/ftbase",
    "base/ftbbox",
    "base/ftbitmap",
    "base/ftdebug",
    "base/ftfstype",
    "base/ftgasp",
    "base/ftglyph",
    "base/ftinit",
    "base/ftstroke",
    "base/ftsynth",
    "base/ftsystem",
    "base/fttype1",
    "cff/cff",
    "cid/type1cid",
    "psaux/psaux",
    "pshinter/pshinter",
    "psnames/psnames",
    "raster/raster",
    "sfnt/sfnt",
    "smooth/smooth",
    "truetype/truetype",
    "type1/type1",
];

/// The files of libjpeg-turbo that do not depend on how many bits a sample has.
/// The rest are included by those in `wrapper`. MuPDF brings `jmemnobs`.
const JPEG: [&str; 29] = [
    "jaricom",
    "jcapimin",
    "jcarith",
    "jchuff",
    "jcicc",
    "jcinit",
    "jclhuff",
    "jcmarker",
    "jcmaster",
    "jcomapi",
    "jcparam",
    "jcphuff",
    "jctrans",
    "jdapimin",
    "jdarith",
    "jdatadst",
    "jdatasrc",
    "jdhuff",
    "jdicc",
    "jdinput",
    "jdlhuff",
    "jdmarker",
    "jdmaster",
    "jdphuff",
    "jdtrans",
    "jerror",
    "jfdctflt",
    "jmemmgr",
    "jpeg_nbits",
];

/// Every C or C++ file directly in these folders, always in the same order.
fn sources(folders: &[&str]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for folder in folders {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let kind = path.extension().and_then(|kind| kind.to_str());
            if matches!(kind, Some("c" | "cc")) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

fn main() {
    // Whole folders: a change to a header rebuilds what includes it too.
    println!("cargo:rerun-if-changed=mupdf");
    println!("cargo:rerun-if-changed=wrapper");
    // The display's colors, see mupdf/source/fitz/colorspace.c, and the kernels
    // for the graphics processor in wrapper/metal.
    for framework in [
        "CoreGraphics",
        "Accelerate",
        "CoreFoundation",
        "Foundation",
        "Metal",
    ] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    // The Mac's own zlib unpacks nearly twice as fast as the one here, which only
    // packs what is saved.
    println!("cargo:rustc-link-lib=z");

    let mut base = cc::Build::new();
    base.warnings(false)
        .define("NDEBUG", None)
        // Keeps MuPDF's names out of the finished program's export table.
        .flag("-fvisibility=hidden")
        .include("mupdf/include");
    for (name, value) in FEATURES {
        base.define(name, value);
    }
    let mut objects = Vec::new();
    let mut compile = |files: Vec<PathBuf>, setup: &dyn Fn(&mut cc::Build)| {
        let mut build = base.clone();
        setup(&mut build);
        objects.extend(build.files(files).compile_intermediates());
    };

    compile(
        sources(&[
            "mupdf/source/fitz",
            "mupdf/source/pdf",
            "mupdf/source/html",
            "mupdf/source/reflow",
            "mupdf/generated/resources/fonts/urw",
            "wrapper",
        ]),
        &|build| {
            build
                .include("mupdf/thirdparty/freetype/include")
                .include("mupdf/scripts/freetype")
                .include("mupdf/thirdparty/gumbo-parser/src")
                .include("mupdf/thirdparty/harfbuzz/src")
                .include("mupdf/thirdparty/libjpeg-turbo/src")
                .include("mupdf/scripts/libjpeg-turbo")
                .include("mupdf/thirdparty/lcms2/include")
                .include("mupdf/thirdparty/zlib")
                .include("mupdf/thirdparty/jbig2dec")
                .include("mupdf/thirdparty/openjpeg/src/lib/openjp2")
                .define("HAVE_LCMS2MT", None)
                .define("LCMS2MT_PREFIX", "lcms2mt_")
                .define("OPJ_STATIC", None)
                .define("MEMENTO_MUPDF_HACKS", None);
        },
    );
    compile(
        FREETYPE
            .iter()
            .map(|name| format!("mupdf/thirdparty/freetype/src/{name}.c").into())
            .collect(),
        &|build| {
            build
                .include("mupdf/thirdparty/freetype/include")
                .include("mupdf/scripts/freetype")
                .define("FT_CONFIG_MODULES_H", "\"slimftmodules.h\"")
                .define("FT_CONFIG_OPTIONS_H", "\"slimftoptions.h\"")
                .define("FT2_BUILD_LIBRARY", None);
        },
    );
    compile(sources(&["mupdf/thirdparty/gumbo-parser/src"]), &|build| {
        build.std("c99");
    });
    compile(
        sources(&[
            "mupdf/thirdparty/harfbuzz/src",
            "mupdf/thirdparty/harfbuzz/src/graph",
        ]),
        &|build| {
            build
                .cpp(true)
                .cpp_link_stdlib(None)
                .std("gnu++11")
                .include("mupdf/include/mupdf")
                .include("mupdf/thirdparty/harfbuzz/src")
                .include("mupdf/thirdparty/freetype/include")
                .include("mupdf/scripts/freetype")
                .define("HAVE_FALLBACK", "1")
                .define("HAVE_FREETYPE", None)
                .define("HAVE_OT", None)
                .define("HAVE_ROUND", None)
                .define("HAVE_UCDN", None)
                .define("HB_NO_MT", None)
                .define("HB_NO_PRAGMA_GCC_DIAGNOSTIC", None)
                .define("hb_malloc_impl", "fz_hb_malloc")
                .define("hb_calloc_impl", "fz_hb_calloc")
                .define("hb_free_impl", "fz_hb_free")
                .define("hb_realloc_impl", "fz_hb_realloc")
                .flag("-w")
                .flag("-fno-exceptions")
                .flag("-fno-rtti")
                .flag("-fno-threadsafe-statics")
                .flag("-fvisibility-inlines-hidden");
        },
    );
    let mut jpeg = sources(&["mupdf/thirdparty/libjpeg-turbo/src/wrapper"]);
    jpeg.extend(JPEG.map(|name| format!("mupdf/thirdparty/libjpeg-turbo/src/{name}.c").into()));
    let arm64 = env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "aarch64";
    if arm64 {
        jpeg.push("mupdf/thirdparty/libjpeg-turbo/simd/jsimd.c".into());
        jpeg.extend(sources(&[
            "mupdf/thirdparty/libjpeg-turbo/simd/arm/aarch64",
        ]));
        jpeg.extend(sources(&["mupdf/thirdparty/libjpeg-turbo/simd/arm"]));
        jpeg.retain(|path| !path.to_str().unwrap().ends_with("ext-neon.c"));
    }
    compile(jpeg, &|build| {
        build
            .include("mupdf/scripts/libjpeg-turbo")
            .include("mupdf/thirdparty/libjpeg-turbo/src")
            .include("mupdf/thirdparty/libjpeg-turbo/simd/arm")
            .define("NO_GETENV", None);
    });
    compile(sources(&["mupdf/thirdparty/lcms2/src"]), &|build| {
        build
            .include("mupdf/thirdparty/lcms2/include")
            .define("HAVE_LCMS2MT", None)
            .define("LCMS2MT_PREFIX", "lcms2mt_");
    });
    compile(sources(&["mupdf/thirdparty/zlib"]), &|build| {
        build
            .define("HAVE_UNISTD_H", None)
            .define("HAVE_STDARG_H", None);
    });
    compile(sources(&["mupdf/thirdparty/jbig2dec"]), &|build| {
        build
            .define("HAVE_STDINT_H", None)
            .define("JBIG_EXTERNAL_MEMENTO_H", "\"mupdf/memento.h\"");
    });
    compile(
        sources(&["mupdf/thirdparty/openjpeg/src/lib/openjp2"]),
        &|build| {
            build
                .define("OPJ_STATIC", None)
                .define("MUTEX_pthread", "1");
        },
    );
    compile(
        vec![
            "wrapper/metal/cove_metal.m".into(),
            "wrapper/metal/cove_metal_ps4_compiler.c".into(),
            "wrapper/metal/cove_metal_ps4_ranges.c".into(),
        ],
        &|build| {
            build.opt_level(3).flag("-fobjc-arc");
            if arm64 {
                build.flag("-mcpu=apple-m1");
            }
        },
    );
    cc::Build::new().objects(objects).compile("mupdf");

    bindings();
}

fn bindings() {
    let mut builder = bindgen::builder()
        .header("wrapper/metal/cove_metal.h")
        .clang_arg("-Imupdf/include")
        .allowlist_recursively(false)
        .allowlist_type("FILE")
        .opaque_type("FILE")
        .allowlist_type("cmap_splay")
        .allowlist_item("(fz|FZ|pdf|PDF|mupdf|cove|COVE)_.*")
        // These take a va_list.
        .blocklist_function("fz_vthrow")
        .blocklist_function("fz_vwarn")
        .blocklist_function("fz_vlog_error_printf")
        .blocklist_function("fz_append_vprintf")
        .blocklist_function("fz_write_vprintf")
        .blocklist_function("fz_vsnprintf")
        .blocklist_function("fz_format_string")
        // What MuPDF was built with, and what only its own C may use.
        .blocklist_var("FZ_VERSION.*")
        .blocklist_var("FZ_ENABLE_.*")
        .blocklist_var("FZ_PLOTTERS_.*")
        .blocklist_item("fz_jmp_buf")
        .blocklist_function("fz_var_imp")
        .blocklist_function("fz_push_try")
        .blocklist_function("fz_do_.*")
        .blocklist_var("FZ_JMPBUF_ALIGN")
        .blocklist_type("fz_error_stack_slot")
        .blocklist_type("fz_error_context")
        .blocklist_type("fz_warn_context")
        .blocklist_type("fz_aa_context")
        .blocklist_type("fz_activity_.*")
        .blocklist_function("fz_register_activity_logger")
        .opaque_type("fz_context")
        .blocklist_type("fz_new_context_imp")
        .blocklist_type("fz_lock")
        .blocklist_type("fz_unlock")
        .prepend_enum_name(false)
        .use_core();
    for path in sources(&["wrapper"]) {
        builder = builder.header(path.to_str().unwrap());
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    builder
        .generate()
        .unwrap()
        .write_to_file(out.join("bindings.rs"))
        .unwrap();
}
