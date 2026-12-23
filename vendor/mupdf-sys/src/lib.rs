//! MuPDF's C functions, those of `wrapper` among them.
//!
//! MuPDF ends the whole program when it throws an error that nothing catches.
//! Call only what cannot throw directly; `wrapper` catches for the rest.
#![no_std]
#![allow(non_upper_case_globals)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(clippy::all)]

include!(concat!(env!("OUT_DIR"), "/bindings.rs"));
