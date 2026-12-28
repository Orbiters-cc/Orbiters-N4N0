//! A binary FBX 7.4 with skinned meshes and blend shapes, as Blender writes them: compressed arrays.
use flate2::{Compression, write::ZlibEncoder};
use std::io::Write;
pub enum P {
    I(i32),
    L(i64),
    D(f64),
    S(String),
    Is(Vec<i32>),
    Ds(Vec<f64>),
}
pub struct N(pub &'static str, pub Vec<P>, pub Vec<N>);
fn arr(out: &mut Vec<u8>, t: u8, n: usize, raw: Vec<u8>) {
    let mut z = ZlibEncoder::new(vec![], Compression::new(1));
    z.write_all(&raw).unwrap();
    let z = z.finish().unwrap();
    out.push(t);
    for v in [n as u32, 1, z.len() as u32] {
        out.extend(v.to_le_bytes())
    }
    out.extend(z);
}
fn node(out: &mut Vec<u8>, n: &N) {
    let at = out.len();
    out.extend([0u8; 12]);
    out.push(n.0.len() as u8);
    out.extend(n.0.as_bytes());
    let p0 = out.len();
    for p in &n.1 {
        match p {
            P::I(v) => {
                out.push(b'I');
                out.extend(v.to_le_bytes())
            }
            P::L(v) => {
                out.push(b'L');
                out.extend(v.to_le_bytes())
            }
            P::D(v) => {
                out.push(b'D');
                out.extend(v.to_le_bytes())
            }
            P::S(v) => {
                out.push(b'S');
                out.extend((v.len() as u32).to_le_bytes());
                out.extend(v.as_bytes())
            }
            P::Is(v) => arr(out, b'i', v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect()),
            P::Ds(v) => arr(out, b'd', v.len(), v.iter().flat_map(|x| x.to_le_bytes()).collect()),
        }
    }
    let plen = (out.len() - p0) as u32;
    if !n.2.is_empty() {
        for c in &n.2 {
            node(out, c)
        }
        out.extend([0u8; 13]);
    }
    let end = out.len() as u32;
    out[at..at + 4].copy_from_slice(&end.to_le_bytes());
    out[at + 4..at + 8].copy_from_slice(&(n.1.len() as u32).to_le_bytes());
    out[at + 8..at + 12].copy_from_slice(&plen.to_le_bytes());
}
pub fn write(top: Vec<N>) -> Vec<u8> {
    let mut out = b"Kaydara FBX Binary  \0\x1a\0".to_vec();
    out.extend(7400u32.to_le_bytes());
    for n in &top {
        node(&mut out, n)
    }
    out.extend([0u8; 13]);
    out.extend([0u8; 16]);
    out
}
pub fn named(name: &str, class: &str) -> P {
    P::S(format!("{name}\0\x01{class}"))
}
pub fn p70(items: Vec<(&str, &str, Vec<P>)>) -> N {
    N(
        "Properties70",
        vec![],
        items
            .into_iter()
            .map(|(n, t, v)| {
                let mut p = vec![P::S(n.into()), P::S(t.into()), P::S("".into()), P::S("A".into())];
                p.extend(v);
                N("P", p, vec![])
            })
            .collect(),
    )
}
