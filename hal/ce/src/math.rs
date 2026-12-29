//! The arithmetic an old program calls by name: C's own functions, from the
//! compiler's library (the fast `sin` and `cos` are `rp-hal-mem`'s). On the
//! PC, its C library's.

macro_rules! functions {
    ($($name:ident($($a:ident: $t:ty),+) -> $r:ty;)+) => {
        unsafe extern "C" {
            $(
                #[doc = concat!("C's `", stringify!($name), "`.")]
                #[must_use]
                pub safe fn $name($($a: $t),+) -> $r;
            )+
        }
    };
}

functions! {
    acos(x: f64) -> f64;
    asin(x: f64) -> f64;
    atan(x: f64) -> f64;
    atan2(y: f64, x: f64) -> f64;
    ceil(x: f64) -> f64;
    cos(x: f64) -> f64;
    cosh(x: f64) -> f64;
    exp(x: f64) -> f64;
    floor(x: f64) -> f64;
    fmod(x: f64, y: f64) -> f64;
    ldexp(x: f64, n: i32) -> f64;
    log(x: f64) -> f64;
    log10(x: f64) -> f64;
    pow(x: f64, y: f64) -> f64;
    sin(x: f64) -> f64;
    sinh(x: f64) -> f64;
    sqrt(x: f64) -> f64;
    tan(x: f64) -> f64;
    tanh(x: f64) -> f64;
}
