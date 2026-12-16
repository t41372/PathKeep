//! Times the key derivation a password unlock does (Argon2id with the recommended parameters),
//! so the archive step of an unlock in the long-term measurements can be split into deriving the
//! key and opening the encrypted databases. Run it under the same CPU and memory limits as the
//! app (`perf/linux.sh` uses four CPUs and 8 GB).
use vault_crypto::{Envelope, KdfParams};

fn main() {
    let password = b"a password only this measurement uses";
    let (envelope, _) = Envelope::create(password, KdfParams::RECOMMENDED).expect("create");
    for _ in 0..5 {
        let started = std::time::Instant::now();
        envelope.unwrap(password).expect("unwrap");
        println!("unwrap {} ms", started.elapsed().as_millis());
    }
}
