//! Decoding in a child process (src/child.rs): this program is its own child (started with
//! `CHILD_ARG`). Damaged and cut files, which can make rav1d abort, end as errors here while
//! this process goes on; a good file comes back as `decode` gives it.

use std::path::PathBuf;

use waftmail_avif::{decode, decode_in_child, serve, Error, CHILD_ARG};

fn main() {
    if std::env::args().nth(1).as_deref() == Some(CHILD_ARG) {
        std::process::exit(serve());
    }
    // Reported as libtest reports one test, for CI's summary.
    let name = "decodes_in_a_child_that_may_abort";
    let passed = std::panic::catch_unwind(run).is_ok();
    println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
    let (ok, failed) = if passed { (1, 0) } else { (0, 1) };
    println!("\ntest result: {}. {ok} passed; {failed} failed; 0 ignored; 0 measured; 0 filtered out", if passed { "ok" } else { "FAILED" });
    if !passed {
        std::process::exit(101);
    }
}

fn run() {
    let me: PathBuf = std::env::current_exe().unwrap();
    let child = |bytes: &[u8]| decode_in_child(bytes, &me, &[CHILD_ARG]);
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for name in ["gradient-8bit-420.avif", "gradient-8bit-444.avif", "gradient-alpha-10bit-444.avif"] {
        let bytes = std::fs::read(fixtures.join(name)).unwrap();
        let picture = child(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(picture, decode(&bytes).unwrap(), "{name}: the child's picture is decode's");
        println!("ok: {name} decoded in the child, {}x{}", picture.width, picture.height);
    }
    assert!(matches!(child(b"\x89PNG\r\n\x1a\nnot an avif"), Err(Error::Child(_))));
    let real = std::fs::read(fixtures.join("gradient-8bit-420.avif")).unwrap();
    for cut in [12, 40, real.len() / 2, real.len() - 20] {
        let result = child(&real[..cut]);
        assert!(result.is_err(), "{cut} bytes decoded");
        println!("ok: cut to {cut} bytes: {}", result.unwrap_err());
    }
    // The picture's data damaged: rav1d 1.1.0 aborts on this one (decode.rs:4997) - the child
    // ends, this process doesn't.
    let mut damaged = real.clone();
    let n = damaged.len();
    for b in &mut damaged[n - 200..n - 100] {
        *b ^= 0x5a;
    }
    let result = child(&damaged);
    assert!(matches!(result, Err(Error::Child(_))), "the damaged file: {result:?}");
    println!("ok: damaged: {result:?}");
    // A program that isn't a decoder.
    let missing = decode_in_child(&real, &me.with_file_name("no-such-program"), &[]);
    assert!(matches!(missing, Err(Error::Child(_))), "{missing:?}");
    println!("ok: all child decodes");
}
