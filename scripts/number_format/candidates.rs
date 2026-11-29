//! Export candidate boundaries from the same scanner used by desktop dictation.
#[allow(dead_code)]
#[path = "../../src-tauri/src/services/number_format.rs"]
mod number_format;
use std::io::{self, BufRead, Write};
fn main() -> io::Result<()> {
    let format = std::env::args().nth(1).as_deref() == Some("--format");
    let mut out = io::BufWriter::new(io::stdout().lock());
    for bytes in io::stdin().lock().split(0) {
        let bytes = bytes?;
        let text = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
        if format {
            out.write_all(number_format::format_numbers(text).as_bytes())?;
            out.write_all(&[0])?;
        } else {
            number_format::visit_candidates(text, |start, end, _, minute| {
                write!(out, "{start},{end},{} ", usize::from(minute.is_some())).unwrap();
            });
            writeln!(out)?;
        }
    }
    Ok(())
}
