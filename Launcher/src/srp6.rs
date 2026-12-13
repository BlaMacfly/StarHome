//! SRP6 de NexusForever (NexusForever.Cryptography.Srp6Provider / PasswordProvider), porté à l'identique pour créer
//! des comptes directement en base, serveur arrêté ou non. Vérifié contre des vecteurs produits par le code C#.

use num_bigint::BigUint;
use sha2::{Digest, Sha256};

/// N en petit-boutiste, tel qu'écrit dans Srp6Provider (BigInteger(bytes, isUnsigned: true)).
const N_LE: [u8; 128] = [
    0xE3, 0x06, 0xEB, 0xC0, 0x2F, 0x1D, 0xC6, 0x9F, 0x5B, 0x43, 0x76, 0x83, 0xFE, 0x38, 0x51, 0xFD, 0x9A, 0xAA, 0x6E, 0x97, 0xF4, 0xCB, 0xD4, 0x2F,
    0xC0, 0x6C, 0x72, 0x05, 0x3C, 0xBC, 0xED, 0x68, 0xEC, 0x57, 0x0E, 0x66, 0x66, 0xF5, 0x29, 0xC5, 0x85, 0x18, 0xCF, 0x7B, 0x29, 0x9B, 0x55, 0x82,
    0x49, 0x5D, 0xB1, 0x69, 0xAD, 0xF4, 0x8E, 0xCE, 0xB6, 0xD6, 0x54, 0x61, 0xB4, 0xD7, 0xC7, 0x5D, 0xD1, 0xDA, 0x89, 0x60, 0x1D, 0x5C, 0x49, 0x8E,
    0xE4, 0x8B, 0xB9, 0x50, 0xE2, 0xD8, 0xD5, 0xE0, 0xE0, 0xC6, 0x92, 0xD6, 0x13, 0x48, 0x3B, 0x38, 0xD3, 0x81, 0xEA, 0x96, 0x74, 0xDF, 0x74, 0xD6,
    0x76, 0x65, 0x25, 0x9C, 0x4C, 0x31, 0xA2, 0x9E, 0x0B, 0x3C, 0xFF, 0x75, 0x87, 0x61, 0x72, 0x60, 0xE8, 0xC5, 0x8F, 0xFA, 0x0A, 0xF8, 0x33, 0x9C,
    0xD6, 0x8D, 0xB3, 0xAD, 0xB9, 0x0A, 0xAF, 0xEE,
];

/// Inverse l'ordre des groupes de 4 octets (ReverseBytesAsUInt32).
fn reverse_u32_groups(a: &mut [u8]) {
    let len = a.len();
    let mut j = len as isize - 4;
    let mut i = 0usize;
    while i < len / 2 {
        for k in 0..4 {
            a.swap(i + k, j as usize + k);
        }
        i += 4;
        j -= 4;
    }
}

/// Hash(reverse, entiers…) : chaque entier en petit-boutiste minimal, complété à un multiple de 4 octets.
fn hash(reverse: bool, ints: &[&BigUint]) -> BigUint {
    let mut h = Sha256::new();
    for n in ints {
        let mut b = n.to_bytes_le();
        let pad = b.len() % 4;
        if pad != 0 {
            b.resize(b.len() + 4 - pad, 0);
        }
        h.update(&b);
    }
    let mut out: Vec<u8> = h.finalize().to_vec();
    if reverse {
        reverse_u32_groups(&mut out);
    }
    BigUint::from_bytes_le(&out)
}

/// Octets de BigInteger.ToByteArray() (signé) : petit-boutiste, plus un octet nul si le bit de poids fort est levé.
fn signed_bytes_le(n: &BigUint) -> Vec<u8> {
    let mut b = n.to_bytes_le();
    if b.last().map(|x| x & 0x80 != 0).unwrap_or(false) {
        b.push(0);
    }
    b
}

pub fn verifier(salt: &[u8], email: &str, password: &str) -> Vec<u8> {
    let identity = email.to_lowercase();
    let p = Sha256::digest(format!("{identity}:{password}").as_bytes()).to_vec();
    let x = hash(true, &[&BigUint::from_bytes_le(salt), &BigUint::from_bytes_le(&p)]);
    let n = BigUint::from_bytes_le(&N_LE);
    let v = BigUint::from(2u32).modpow(&x, &n);
    signed_bytes_le(&v)
}

fn hex_upper(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

/// (sel, vérificateur) en hexadécimal majuscule, comme PasswordProvider.GenerateSaltAndVerifier.
pub fn salt_and_verifier(email: &str, password: &str) -> (String, String) {
    let salt = crate::util::random_bytes(16);
    let v = verifier(&salt, email, password);
    (hex_upper(&salt), hex_upper(&v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn salt() -> Vec<u8> {
        (0..16u32).map(|i| (i * 17 + 3) as u8).collect()
    }

    // Vecteurs produits par NexusForever.Cryptography.Srp6Provider.GenerateVerifier (commit 65773cff).
    #[test]
    fn matches_nexusforever_vectors() {
        assert_eq!(hex_upper(&salt()), "031425364758697A8B9CADBECFE0F102");
        assert_eq!(
            hex_upper(&verifier(&salt(), "joueur@starhome.local", "MotDePasse123")),
            "45682B4F4A971E8363692A8072AA8C80BCEDF2171F3CA00E18850F191251280E64A66A5EFFFB74D453CAF234E8F887E695A05F869C5E6D7CC26A25A8B2F11355A10FAEC4D8FDFA2423877E5D5F3D0353F37977A364FAE42441850F5CB5DB2B6014FCCFE86405E33092209EC2D07CC2863F6CE7815E2B37B926EB977545BA1CC300"
        );
        assert_eq!(
            hex_upper(&verifier(&salt(), "a@b.c", "x")),
            "C4A4A8941C2324CE44C354B2AC107F577088DB6E50B08CE4DCAD849BDB277969737D0B6E5CDD69D0112E62A62103893F7F7E02737B410628586F0C4DACE3A6459C9B650F3BF0BB35F3F53C23819BC13D2CBEAA99757D2E04586715A52D5F8A22FD5B8E87C06BE726520E1547A0AE86505D32236ADE0D7C19DF734F080471D38400"
        );
        assert_eq!(
            hex_upper(&verifier(&salt(), "test@test.com", "été!")),
            "C4DF48442F11CC9DB19103C3E32BFF6A46529F0EF309B540449748D72405C6FD8603C93E7F4A10011E6D7C04F7FDBF4E08A473721F7FB109DC63A50844D5346E9A05FF592CBC813D6DCF67B157278AE3FEE4A13699BE2452C1E2E329E6F475580ECFBD113D5DA82D75370826B6C88C47682058E887004E9298020BC0497511AA00"
        );
    }

    #[test]
    fn email_is_case_insensitive() {
        assert_eq!(verifier(&salt(), "Joueur@StarHome.local", "MotDePasse123"), verifier(&salt(), "joueur@starhome.local", "MotDePasse123"));
    }
}
