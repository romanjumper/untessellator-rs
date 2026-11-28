//! STL loading: binary or ASCII, to flat non-indexed positions (9 numbers per triangle).

use std::fs;
use std::path::Path;

pub fn load(path: &Path) -> Result<Vec<f64>, String> {
    let data = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&data).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn parse(data: &[u8]) -> Result<Vec<f64>, String> {
    // A binary STL's size is fixed by its triangle count; an ASCII one starts with "solid" (so may a binary header,
    // which is why the size decides first).
    if data.len() >= 84 {
        let n = u32::from_le_bytes([data[80], data[81], data[82], data[83]]) as usize;
        if 84 + 50 * n == data.len() {
            return Ok(binary(data, n));
        }
    }
    let text =
        std::str::from_utf8(data).map_err(|_| "neither a binary nor an ASCII STL".to_string())?;
    if !text.trim_start().starts_with("solid") {
        return Err("neither a binary nor an ASCII STL".into());
    }
    ascii(text)
}

fn binary(data: &[u8], n: usize) -> Vec<f64> {
    let mut out = Vec::with_capacity(n * 9);
    for i in 0..n {
        let o = 84 + 50 * i + 12;
        for k in 0..9 {
            let b = &data[o + 4 * k..o + 4 * k + 4];
            out.push(f32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f64);
        }
    }
    out
}

fn ascii(text: &str) -> Result<Vec<f64>, String> {
    let mut out = Vec::new();
    let mut corners = 0;
    for line in text.lines() {
        let mut it = line.split_whitespace();
        if it.next() != Some("vertex") {
            continue;
        }
        for _ in 0..3 {
            let v: f64 = it
                .next()
                .ok_or("a vertex with fewer than 3 numbers")?
                .parse()
                .map_err(|_| "a vertex coordinate that is not a number")?;
            // stored as float32, as a binary STL (and the studio) would hold it
            out.push(v as f32 as f64);
        }
        corners += 1;
    }
    if corners % 3 != 0 {
        return Err("a facet without exactly 3 vertices".into());
    }
    Ok(out)
}
