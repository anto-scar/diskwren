//! Piccoli volumi NTFS costruiti in memoria, per le prove di `mft` e `vivo`.
#![allow(dead_code)]
use diskwren::mft::{self, LeggiA, Mft};
use std::io;

pub const CLUSTER: usize = 4096;
pub const REC: usize = 1024;
/// Record per cluster.
pub const PER: usize = CLUSTER / REC;
/// Dove comincia la MFT nelle immagini semplici.
pub const LCN: u64 = 4;
pub const USATO: u16 = 1;
pub const CARTELLA: u16 = 3;
pub const RADICE: u64 = 5 | 5 << 48;

#[derive(Clone)]
pub struct Memoria(pub Vec<u8>);
impl LeggiA for Memoria {
    fn leggi_a(&self, off: u64, buf: &mut [u8]) -> io::Result<()> {
        let o = usize::try_from(off).map_err(|_| io::ErrorKind::UnexpectedEof)?;
        let b = o.checked_add(buf.len()).and_then(|f| self.0.get(o..f)).ok_or(io::ErrorKind::UnexpectedEof)?;
        buf.copy_from_slice(b);
        Ok(())
    }
}

pub fn metti(b: &mut [u8], o: usize, v: &[u8]) {
    b[o..o + v.len()].copy_from_slice(v);
}

/// Data run nel formato di NTFS: lunghezza e distanza dal tratto precedente.
pub fn codifica(r: &[(Option<u64>, u64)]) -> Vec<u8> {
    let mut out = vec![];
    let mut prima = 0i64;
    for &(lcn, n) in r {
        let n = n.to_le_bytes();
        let nl = 8 - n.iter().rev().take_while(|b| **b == 0).count().min(7);
        match lcn {
            None => {
                out.push(nl as u8);
                out.extend(&n[..nl]);
            }
            Some(l) => {
                let d = l as i64 - prima;
                prima = l as i64;
                let no = (1..8).find(|k| d >= -(1i64 << (k * 8 - 1)) && d < 1i64 << (k * 8 - 1)).unwrap_or(8);
                out.push((no << 4 | nl) as u8);
                out.extend(&n[..nl]);
                out.extend(&d.to_le_bytes()[..no]);
            }
        }
    }
    out.push(0);
    out
}

/// Attributo col contenuto nel record. `nome` serve ai flussi alternativi.
pub fn residente(tipo: u32, nome: &str, v: &[u8]) -> Vec<u8> {
    let w: Vec<u8> = nome.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let dove = (0x18 + w.len()).next_multiple_of(8);
    let mut a = vec![0u8; (dove + v.len()).next_multiple_of(8)];
    let lun = a.len() as u32;
    metti(&mut a, 0, &tipo.to_le_bytes());
    metti(&mut a, 4, &lun.to_le_bytes());
    a[9] = (w.len() / 2) as u8;
    metti(&mut a, 0x0A, &0x18u16.to_le_bytes());
    metti(&mut a, 0x10, &(v.len() as u32).to_le_bytes());
    metti(&mut a, 0x14, &(dove as u16).to_le_bytes());
    metti(&mut a, 0x18, &w);
    metti(&mut a, dove, v);
    a
}
/// Attributo col contenuto altrove; `vcn` diverso da 0 = continuazione di un altro.
pub fn altrove(tipo: u32, nome: &str, vcn: u64, size: u64, r: &[(Option<u64>, u64)]) -> Vec<u8> {
    let w: Vec<u8> = nome.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let dove = (0x40 + w.len()).next_multiple_of(8);
    let r = codifica(r);
    let mut a = vec![0u8; (dove + r.len()).next_multiple_of(8)];
    let lun = a.len() as u32;
    metti(&mut a, 0, &tipo.to_le_bytes());
    metti(&mut a, 4, &lun.to_le_bytes());
    a[8] = 1;
    a[9] = (w.len() / 2) as u8;
    metti(&mut a, 0x0A, &0x40u16.to_le_bytes());
    metti(&mut a, 0x10, &vcn.to_le_bytes());
    metti(&mut a, 0x20, &(dove as u16).to_le_bytes());
    metti(&mut a, 0x30, &size.to_le_bytes());
    metti(&mut a, 0x40, &w);
    metti(&mut a, dove, &r);
    a
}
pub fn date(creato: u64, modificato: u64, attrs: u32) -> Vec<u8> {
    let mut v = [0u8; 0x48];
    metti(&mut v, 0, &creato.to_le_bytes());
    metti(&mut v, 8, &modificato.to_le_bytes());
    metti(&mut v, 0x20, &attrs.to_le_bytes());
    residente(0x10, "", &v)
}
pub fn nome_largo(padre: u64, w: &[u16], tipo: u8) -> Vec<u8> {
    let mut v = vec![0u8; 0x42];
    metti(&mut v, 0, &padre.to_le_bytes());
    v[0x40] = w.len() as u8;
    v[0x41] = tipo;
    v.extend(w.iter().flat_map(|c| c.to_le_bytes()));
    residente(0x30, "", &v)
}
pub fn nome(padre: u64, n: &str) -> Vec<u8> {
    nome_largo(padre, &n.encode_utf16().collect::<Vec<_>>(), 1)
}
pub fn rif(n: u64) -> u64 {
    n | 1 << 48
}

pub fn record(seq: u16, flag: u16, base: u64, attr: &[Vec<u8>]) -> Vec<u8> {
    let mut r = vec![0u8; REC];
    metti(&mut r, 0, b"FILE");
    metti(&mut r, 4, &0x30u16.to_le_bytes());
    metti(&mut r, 6, &3u16.to_le_bytes());
    metti(&mut r, 0x10, &seq.to_le_bytes());
    metti(&mut r, 0x14, &0x38u16.to_le_bytes());
    metti(&mut r, 0x16, &flag.to_le_bytes());
    metti(&mut r, 0x1C, &(REC as u32).to_le_bytes());
    metti(&mut r, 0x20, &base.to_le_bytes());
    let mut o = 0x38;
    for a in attr {
        metti(&mut r, o, a);
        o += a.len();
    }
    metti(&mut r, o, &[0xFF; 4]);
    metti(&mut r, 0x18, &(o as u32 + 8).to_le_bytes());
    proteggi(&mut r);
    r
}
/// Il contrario di `fixup`: mette il contrassegno alla fine di ogni settore.
pub fn proteggi(r: &mut [u8]) {
    let usn = [7u8, 0];
    metti(r, 0x30, &usn);
    for s in 1..=REC / 512 {
        let p = s * 512 - 2;
        let vero = [r[p], r[p + 1]];
        metti(r, 0x30 + s * 2, &vero);
        metti(r, p, &usn);
    }
}

/// Dà a ogni attributo il suo numero, come fa NTFS: l'elenco degli attributi lo riporta.
pub fn numera(attr: &mut [Vec<u8>]) {
    for (k, a) in attr.iter_mut().enumerate() {
        metti(a, 0x0E, &(k as u16 + 1).to_le_bytes());
    }
}
/// Elenco degli attributi di un file diviso su più record: (riferimento al record, attributi).
pub fn elenco(parti: &[(u64, &[Vec<u8>])]) -> Vec<u8> {
    let mut v: Vec<(u32, u64, Vec<u8>)> = vec![];
    for (rif, attr) in parti {
        for a in attr.iter().filter(|a| a[0] != 0x20) {
            let vcn = if a[8] != 0 { u64::from_le_bytes(a[0x10..0x18].try_into().unwrap()) } else { 0 };
            let mut x = vec![0u8; 0x20];
            metti(&mut x, 0, &a[..4]);
            metti(&mut x, 4, &0x20u16.to_le_bytes());
            metti(&mut x, 8, &vcn.to_le_bytes());
            metti(&mut x, 0x10, &rif.to_le_bytes());
            metti(&mut x, 0x18, &a[0x0E..0x10]);
            v.push((a[0] as u32, vcn, x));
        }
    }
    v.sort_by_key(|x| (x.0, x.1));
    v.into_iter().flat_map(|x| x.2).collect()
}

/// Un volume con la MFT nei tratti indicati (cluster iniziale, quanti cluster).
pub struct Volume {
    pub record: Vec<Vec<u8>>,
    pub tratti: Vec<(u64, u64)>,
    pub extra: Vec<(u64, Vec<u8>)>,
}
impl Volume {
    /// MFT in un pezzo solo, con $MFT, la radice e i record indicati.
    pub fn nuovo(altri: &[(usize, Vec<u8>)]) -> Self {
        let n = altri.iter().map(|x| x.0 + 1).max().unwrap_or(0).max(24).next_multiple_of(PER);
        let cl = (n / PER) as u64;
        let mut record_ = vec![vec![0u8; REC]; n];
        record_[0] = record(1, USATO, 0, &[date(1, 2, 6), nome(RADICE, "$MFT"), altrove(0x80, "", 0, (n * REC) as u64, &[(Some(LCN), cl)])]);
        record_[5] = record(5, CARTELLA, 0, &[date(1, 2, 0x10), nome(RADICE, ".")]);
        for (k, r) in altri {
            record_[*k] = r.clone();
        }
        Volume { record: record_, tratti: vec![(LCN, cl)], extra: vec![] }
    }
    pub fn immagine(&self) -> Memoria {
        let fine = self.tratti.iter().map(|t| t.0 + t.1).chain(self.extra.iter().map(|e| e.0 + 1)).max().unwrap() + 2;
        let mut b = vec![0u8; fine as usize * CLUSTER];
        metti(&mut b, 3, b"NTFS    ");
        metti(&mut b, 0x0B, &512u16.to_le_bytes());
        b[0x0D] = (CLUSTER / 512) as u8;
        metti(&mut b, 0x28, &(fine * CLUSTER as u64 / 512).to_le_bytes());
        metti(&mut b, 0x30, &self.tratti[0].0.to_le_bytes());
        b[0x40] = 0xF6; // -10: record da 2^10 byte
        let posti = self.tratti.iter().flat_map(|t| t.0..t.0 + t.1).flat_map(|c| (0..PER).map(move |k| c as usize * CLUSTER + k * REC));
        for (p, r) in posti.zip(&self.record) {
            metti(&mut b, p, r);
        }
        for (c, d) in &self.extra {
            metti(&mut b, *c as usize * CLUSTER, d);
        }
        Memoria(b)
    }
    pub fn leggi(&self) -> io::Result<Mft> {
        mft::leggi(&self.immagine(), &|_, _| {})
    }
}
