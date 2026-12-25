//! Elenco dei file di un archivio, in sola lettura: `cargo run --release --example archivio -- "C:\...\x.7z"`
fn main() {
    for a in std::env::args().skip(1) {
        match diskwren::archivio::elenco(&a) {
            Some(v) => v.iter().for_each(|x| println!("{:08X} {:>12} {}", x.crc, x.size, x.nome)),
            None => println!("{a}: non leggibile con certezza"),
        }
    }
}
