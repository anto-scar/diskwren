//! Prove del lettore della MFT su piccole immagini NTFS costruite in memoria.
//! Non toccano nessun file: girano anche con `cargo test` da solo.
use diskwren::indice::*;
use diskwren::mft::LeggiA;
use std::io;

#[path = "comune/ntfs.rs"]
mod ntfs;
use ntfs::*;

fn indice(d: &dyn LeggiA) -> io::Result<Indice> {
    let mut ix = Indice::default();
    ix.aggiungi_mft("C:", d, &|_, _| {})?;
    ix.completa();
    Ok(ix)
}
fn voce(ix: &Indice, p: &str) -> Voce {
    ix.voci[ix.trova(p).unwrap_or_else(|| panic!("manca {p}")) as usize]
}

#[test]
fn percorsi_somme_e_nomi_non_ascii() {
    let v = Volume::nuovo(&[
        (24, record(1, CARTELLA, 0, &[date(10, 20, 0x10), nome(RADICE, "Città")])),
        (25, record(1, CARTELLA, 0, &[date(10, 20, 0x10), nome(rif(24), "日本 🐦")])),
        (26, record(1, USATO, 0, &[date(30, 40, 0x20), nome(rif(25), "PERCHÉ.txt"), residente(0x80, "", b"ciao")])),
        (27, record(1, USATO, 0, &[date(1, 2, 0x20), nome(rif(24), "grande.bin"), altrove(0x80, "", 0, 9000, &[(Some(50), 3)])])),
    ]);
    let ix = indice(&v.immagine()).unwrap();
    let i = ix.trova("c:\\città\\日本 🐦\\perché.TXT").unwrap();
    assert_eq!(ix.percorso(i), "C:\\Città\\日本 🐦\\PERCHÉ.txt");
    let f = ix.voci[i as usize];
    // un file piccolo sta dentro il record: non occupa cluster
    assert_eq!((f.size, f.alloc, f.ctime, f.mtime, f.dir()), (4, 0, 30, 40, false));
    let g = voce(&ix, "C:\\Città\\grande.bin");
    assert_eq!((g.size, g.alloc), (9000, 3 * CLUSTER as u64));
    let d = voce(&ix, "C:\\Città");
    assert_eq!((d.size, d.alloc, d.dir()), (9004, 3 * CLUSTER as u64, true));
    assert_eq!(ix.dischi[0].scartati, 0);
    assert_eq!(ix.dischi[0].metodo, Metodo::Mft);
}

#[test]
fn nomi_corti_e_nomi_rovinati() {
    let v = Volume::nuovo(&[
        // tipo 2 = nome corto DOS: è un doppione di quello lungo
        (24, record(1, USATO, 0, &[date(1, 2, 0), nome_largo(RADICE, &"NOMELU~1.TXT".encode_utf16().collect::<Vec<_>>(), 2), nome(RADICE, "nome lungo.txt")])),
        // mezzo carattere: NTFS lo ammette, UTF-8 no
        (25, record(1, USATO, 0, &[date(1, 2, 0), nome_largo(RADICE, &[b'a' as u16, 0xD800, b'b' as u16], 1)])),
    ]);
    let ix = indice(&v.immagine()).unwrap();
    assert!(ix.trova("C:\\nome lungo.txt").is_some());
    assert!(ix.trova("C:\\NOMELU~1.TXT").is_none());
    assert_eq!(voce(&ix, "C:\\nome lungo.txt").flag, 0, "il nome corto non è un hard link");
    assert!(ix.trova("C:\\a\u{FFFD}b").is_some());
}

#[test]
fn hard_link_contato_una_volta() {
    let dati = altrove(0x80, "", 0, 8000, &[(Some(60), 2)]);
    let v = Volume::nuovo(&[
        (24, record(1, CARTELLA, 0, &[date(1, 2, 0x10), nome(RADICE, "a")])),
        (25, record(1, CARTELLA, 0, &[date(1, 2, 0x10), nome(RADICE, "b")])),
        (26, record(1, USATO, 0, &[date(1, 2, 0), nome(rif(24), "uno.txt"), nome(rif(25), "due.txt"), dati])),
    ]);
    let ix = indice(&v.immagine()).unwrap();
    let (a, b) = (voce(&ix, "C:\\a\\uno.txt"), voce(&ix, "C:\\b\\due.txt"));
    assert_eq!(a.flag & (F_LINK | F_PIU_NOMI), F_PIU_NOMI);
    assert_eq!(b.flag & (F_LINK | F_PIU_NOMI), F_LINK);
    assert_eq!((a.alloc, b.alloc), (8192, 0));
    // $MFT occupa 7 cluster, il file 2
    assert_eq!(voce(&ix, "C:").alloc, 9 * CLUSTER as u64);
}

#[test]
fn spazio_di_sparsi_flussi_e_badclus() {
    let v = Volume::nuovo(&[
        // $BadClus dichiara tutto il disco in un flusso a parte, ma non ne occupa nulla
        (8, record(8, USATO, 0, &[date(1, 2, 6), nome(RADICE, "$BadClus"), residente(0x80, "", b""), altrove(0x80, "$Bad", 0, 1 << 40, &[(None, 1 << 28)])])),
        (24, record(1, USATO, 0, &[date(1, 2, 0x200), nome(RADICE, "sparso"), altrove(0x80, "", 0, 1 << 30, &[(Some(100), 1), (None, 5000), (Some(40), 2)])])),
        (25, record(1, USATO, 0, &[date(1, 2, 0), nome(RADICE, "flussi"), residente(0x80, "", b"abc"), altrove(0x80, "altro", 0, 5000, &[(Some(70), 2)])])),
    ]);
    let ix = indice(&v.immagine()).unwrap();
    let b = voce(&ix, "C:\\$BadClus");
    assert_eq!((b.size, b.alloc, b.flag & F_NTFS), (0, 0, F_NTFS));
    let s = voce(&ix, "C:\\sparso");
    assert_eq!((s.size, s.alloc), (1 << 30, 3 * CLUSTER as u64));
    let f = voce(&ix, "C:\\flussi");
    assert_eq!((f.size, f.alloc), (3, 2 * CLUSTER as u64));
}

#[test]
fn file_diviso_su_piu_record() {
    // il record di estensione viene prima di quello principale: l'ordine non deve contare
    let v = Volume::nuovo(&[
        (24, record(1, USATO, rif(30), &[altrove(0x80, "", 10, 0, &[(Some(200), 4)])])),
        (30, record(1, USATO, 0, &[date(5, 6, 0), nome(RADICE, "video.mp4"), altrove(0x80, "", 0, 55_000, &[(Some(100), 10)])])),
    ]);
    let ix = indice(&v.immagine()).unwrap();
    let f = voce(&ix, "C:\\video.mp4");
    assert_eq!((f.size, f.alloc, f.mtime), (55_000, 14 * CLUSTER as u64, 6));
}

#[test]
fn record_liberi_rovinati_e_orfani() {
    let file = |n: &str| record(1, USATO, 0, &[date(1, 2, 0), nome(RADICE, n)]);
    let mut strappato = file("strappato");
    strappato[1022] ^= 0xFF; // il contrassegno di fine settore non torna
    let mut piccolo = file("piccolo");
    metti(&mut piccolo, 6, &900u16.to_le_bytes()); // tabella dei contrassegni fuori dal record
    let mut baad = file("baad");
    metti(&mut baad, 0, b"BAAD");
    let v = Volume::nuovo(&[
        (24, file("buono")),
        (25, strappato),
        (26, piccolo),
        (27, baad),
        (28, record(1, 0, 0, &[date(1, 2, 0), nome(RADICE, "cancellato")])),
        // la cartella 24 non esiste più: quel record ora è un file
        (29, record(1, USATO, 0, &[date(1, 2, 0), nome(rif(24), "orfano")])),
        // il record della radice è stato riusato: la sequenza non torna
        (30, record(1, USATO, 0, &[date(1, 2, 0), nome(5 | 4 << 48, "vecchio")])),
        // due cartelle una dentro l'altra: non raggiungibili, e nessun giro infinito
        (31, record(1, CARTELLA, 0, &[date(1, 2, 0x10), nome(rif(32), "x")])),
        (32, record(1, CARTELLA, 0, &[date(1, 2, 0x10), nome(rif(31), "y")])),
        (33, record(1, USATO, 0, &[date(1, 2, 0), nome(rif(1 << 40), "lontano")])),
    ]);
    let ix = indice(&v.immagine()).unwrap();
    let nomi: Vec<&str> = ix.figli(ix.dischi[0].radice).iter().map(|&i| ix.nome(i)).collect();
    assert_eq!(nomi, ["$MFT", "buono"]);
    assert_eq!(ix.dischi[0].scartati, 2);
    for n in ["orfano", "vecchio", "x", "y", "lontano"] {
        let i = (0..ix.voci.len() as u32).find(|&i| ix.nome(i) == n).unwrap();
        assert_ne!(ix.voci[i as usize].flag & F_ORFANO, 0, "{n}");
    }
}

#[test]
fn lunghezze_assurde_senza_errori_interni() {
    let base = || record(1, USATO, 0, &[date(1, 2, 0), nome(RADICE, "strano"), altrove(0x80, "", 0, 10, &[(Some(50), 1)])]);
    // dentro il primo settore, dove finiscono intestazione e attributi
    for o in (4..0x130).step_by(2).filter(|o| !(0x30..0x36).contains(o)) {
        for v in [0u16, 1, 0x7FFF, 0xFFFF] {
            let mut r = base();
            metti(&mut r, o, &v.to_le_bytes());
            // sta in un file qualunque: gli altri si devono leggere lo stesso
            let ix = indice(&Volume::nuovo(&[(24, r), (25, record(1, USATO, 0, &[date(1, 2, 0), nome(RADICE, "buono")]))]).immagine()).unwrap();
            assert!(ix.trova("C:\\buono").is_some(), "byte {o:#x} = {v:#x}");
        }
    }
    // tratti da miliardi di cluster: la somma si ferma al massimo, non ricomincia da zero
    let enorme = altrove(0x80, "", 0, u64::MAX, &[(Some(1), u64::MAX), (Some(2), u64::MAX)]);
    let ix = indice(&Volume::nuovo(&[(24, record(1, USATO, 0, &[date(1, 2, 0), nome(RADICE, "enorme"), enorme]))]).immagine()).unwrap();
    assert_eq!(voce(&ix, "C:\\enorme").alloc, u64::MAX);
}

/// MFT in tre tratti: il primo nel record 0, gli altri descritti dal record 6.
fn divisa(elenco_altrove: bool) -> Volume {
    let mut v = Volume::nuovo(&[(47, record(1, USATO, 0, &[date(1, 2, 0), nome(RADICE, "ultimo")])), (30, record(1, USATO, 0, &[date(1, 2, 0), nome(RADICE, "mezzo")]))]);
    v.tratti = vec![(20, 6), (40, 3), (10, 3)];
    let mut elenco = vec![];
    for (vcn, rec) in [(0u64, rif(0)), (6, rif(6))] {
        let mut e = [0u8; 0x20];
        metti(&mut e, 0, &0x80u32.to_le_bytes());
        metti(&mut e, 4, &0x20u16.to_le_bytes());
        metti(&mut e, 8, &vcn.to_le_bytes());
        metti(&mut e, 0x10, &rec.to_le_bytes());
        elenco.extend(e);
    }
    let al = if elenco_altrove { altrove(0x20, "", 0, elenco.len() as u64, &[(Some(50), 1)]) } else { residente(0x20, "", &elenco) };
    v.record[0] = record(1, USATO, 0, &[date(1, 2, 6), al, nome(RADICE, "$MFT"), altrove(0x80, "", 0, (48 * REC) as u64, &[(Some(20), 6)])]);
    v.record[6] = record(1, USATO, rif(0), &[altrove(0x80, "", 6, 0, &[(Some(40), 3), (Some(10), 3)])]);
    v.extra.push((50, elenco));
    v
}
#[test]
fn mft_frammentata() {
    for elenco_altrove in [false, true] {
        let v = divisa(elenco_altrove);
        assert_eq!(v.leggi().unwrap().info.len(), 48);
        let ix = indice(&v.immagine()).unwrap();
        assert!(ix.trova("C:\\mezzo").is_some() && ix.trova("C:\\ultimo").is_some());
        assert_eq!(voce(&ix, "C:\\$MFT").alloc, 12 * CLUSTER as u64);
        // senza il record che descrive il resto non si va avanti a metà
        let mut v = divisa(elenco_altrove);
        v.record[6] = vec![0; REC];
        assert!(v.leggi().is_err());
    }
}

#[test]
fn volumi_non_validi() {
    let buono = || Volume::nuovo(&[]).immagine();
    assert!(indice(&buono()).is_ok());
    let guasti: [(&str, usize, &[u8]); 9] = [
        ("non NTFS", 3, b"EXFAT   "),
        ("settori da 0 byte", 0x0B, &[0, 0]),
        ("cluster da 0 settori", 0x0D, &[0]),
        ("cluster enormi", 0x0D, &[0x81]),
        ("record da 0 byte", 0x40, &[0]),
        ("record troppo grandi", 0x40, &[0x80]),
        ("record da 3 cluster", 0x40, &[3]),
        ("volume vuoto", 0x28, &[0; 8]),
        ("MFT fuori dal volume", 0x30, &[0xFF; 8]),
    ];
    for (cosa, o, b) in guasti {
        let mut m = buono();
        metti(&mut m.0, o, b);
        assert!(indice(&m).is_err(), "{cosa}");
    }
    assert!(indice(&Memoria(vec![])).is_err());
    let mut m = buono();
    m.0.truncate((LCN as usize + 1) * CLUSTER); // il disco finisce a metà della MFT
    assert!(indice(&m).is_err());

    let con = |dim: u64, r: &[(Option<u64>, u64)]| {
        let mut v = Volume::nuovo(&[]);
        v.record[0] = record(1, USATO, 0, &[date(1, 2, 6), nome(RADICE, "$MFT"), altrove(0x80, "", 0, dim, r)]);
        v.leggi().is_err()
    };
    assert!(con(24 * REC as u64, &[(Some(LCN), 5)]), "tratti più corti della MFT");
    assert!(con(24 * REC as u64, &[(Some(LCN), 3), (None, 3)]), "MFT con buchi");
    assert!(con(1 << 50, &[(Some(LCN), 1 << 40)]), "MFT più grande del volume");
    assert!(con(u64::MAX, &[(Some(LCN), 6)]), "dimensione assurda");
    // la radice deve esserci ed essere una cartella
    let mut v = Volume::nuovo(&[]);
    v.record[5] = record(5, USATO, 0, &[date(1, 2, 0), nome(RADICE, ".")]);
    assert!(indice(&v.immagine()).is_err());
}

/// Byte cambiati a caso (sempre gli stessi): il lettore può rifiutare, mai rompersi.
#[test]
fn dati_a_caso() {
    let mut seme = 0x9E37_79B9_7F4A_7C15u64;
    let mut caso = move |n: usize| {
        seme ^= seme << 13;
        seme ^= seme >> 7;
        seme ^= seme << 17;
        (seme >> 16) as usize % n
    };
    let mut letti = 0;
    for giro in 0..3000 {
        let mut v = divisa(giro % 2 == 0);
        v.record[24] = record(1, CARTELLA, 0, &[date(1, 2, 0x10), nome(RADICE, "cartella")]);
        v.record[25] = record(1, USATO, 0, &[date(1, 2, 0), nome(rif(24), "file"), altrove(0x80, "", 0, 9000, &[(Some(30), 2), (None, 4), (Some(9), 1)])]);
        for _ in 0..1 + caso(6) {
            let r = [0, 5, 6, 24, 25][caso(5)];
            // non i contrassegni di settore, altrimenti il record sarebbe subito scartato
            let o = [caso(0x30), 0x38 + caso(0x140)][caso(2)];
            v.record[r][o] = [caso(256) as u8, 0xFF, 0, 0x80][caso(4)];
        }
        let mut m = v.immagine();
        if giro % 5 == 0 {
            m.0[0x0B + caso(0x40)] = caso(256) as u8;
        }
        if let Ok(ix) = indice(&m) {
            letti += 1;
            for i in 0..ix.voci.len() as u32 {
                ix.percorso(i);
            }
        }
    }
    // se venisse rifiutato quasi tutto, la prova non proverebbe nulla
    assert!(letti > 500, "solo {letti} letti");
}
