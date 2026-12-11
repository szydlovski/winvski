//! winvski-sign: the release-side half of the manager's trust model.
//!
//! The manager only trusts a `manifest.json` that comes with a valid ed25519 signature from the
//! key compiled into it (`apps/winvski/keys/manifest.pub`). The signature lives next to the
//! manifest as `manifest.json.sig`: one line, the 64-byte signature over the exact bytes of
//! `manifest.json`, hex-encoded. Signing the raw bytes means no JSON canonicalization is needed;
//! the manifest must simply be served byte for byte as it was signed.
//!
//! The private key never lives in the repository. By default it is
//! `%USERPROFILE%\.winvski\signing.key`; CI can pass it in the `WINVSKI_SIGNING_KEY`
//! environment variable instead (the same hex seed the key file holds).

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ed25519_compact::{KeyPair, PublicKey, Seed, Signature};
use sha2::{Digest, Sha256};

const USAGE: &str = "\
winvski-sign: manifest signing for the winvski manager

USAGE:
    winvski-sign keygen [--key <path>] [--force]
        Create a new key pair. The private seed goes to the key file (default
        %USERPROFILE%\\.winvski\\signing.key); the public key is printed and written
        next to it as signing.pub. Copy it into apps/winvski/keys/manifest.pub.

    winvski-sign pubkey [--key <path>]
        Print the public key of an existing key file.

    winvski-sign sign <manifest.json> [--key <path>] [--out <path>]
        Sign the exact bytes of the manifest and write <manifest.json>.sig.
        Uses WINVSKI_SIGNING_KEY (hex seed) if set, else the key file.

    winvski-sign verify <manifest.json> [--pub <hex|path>] [--sig <path>]
        Check a signature. Defaults to the public key in apps/winvski/keys/manifest.pub.

    winvski-sign hash <file>...
        Print sha256 and size of each file, ready to paste into a manifest entry.
";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("keygen") => keygen(&args[1..]),
        Some("pubkey") => pubkey(&args[1..]),
        Some("sign") => sign(&args[1..]),
        Some("verify") => verify(&args[1..]),
        Some("hash") => hash(&args[1..]),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

type Res = Result<(), String>;

fn flag(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
}

fn positional(args: &[String]) -> Vec<&String> {
    let mut out = Vec::new();
    let mut skip = false;
    for a in args {
        if skip {
            skip = false;
        } else if a == "--force" {
        } else if a.starts_with("--") {
            skip = true;
        } else {
            out.push(a);
        }
    }
    out
}

fn default_key_path() -> PathBuf {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".winvski").join("signing.key")
}

fn key_path(args: &[String]) -> PathBuf {
    flag(args, "--key").map(PathBuf::from).unwrap_or_else(default_key_path)
}

fn keygen(args: &[String]) -> Res {
    let path = key_path(args);
    if path.exists() && !args.iter().any(|a| a == "--force") {
        return Err(format!(
            "{} already exists. Refusing to overwrite a signing key (pass --force if you really mean it).",
            path.display()
        ));
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    }
    let seed = Seed::generate();
    let kp = KeyPair::from_seed(seed);
    let secret = format!(
        "# winvski manifest signing key (ed25519 seed, hex). Keep it secret and out of git.\n{}\n",
        to_hex(seed.as_ref())
    );
    std::fs::write(&path, secret).map_err(|e| format!("write {}: {e}", path.display()))?;
    let pub_hex = to_hex(kp.pk.as_ref());
    let pub_path = path.with_extension("pub");
    std::fs::write(&pub_path, format!("{pub_hex}\n")).map_err(|e| format!("write {}: {e}", pub_path.display()))?;
    eprintln!("wrote {}", path.display());
    eprintln!("wrote {}", pub_path.display());
    println!("{pub_hex}");
    Ok(())
}

fn load_keypair(args: &[String]) -> Result<KeyPair, String> {
    let hex = match std::env::var("WINVSKI_SIGNING_KEY") {
        Ok(v) if !v.trim().is_empty() && flag(args, "--key").is_none() => v,
        _ => {
            let path = key_path(args);
            std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?
        }
    };
    let hex: String = hex
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    let bytes = from_hex(&hex).ok_or("signing key is not valid hex")?;
    let seed = Seed::from_slice(&bytes).map_err(|_| "signing key must be a 32-byte seed")?;
    Ok(KeyPair::from_seed(seed))
}

fn pubkey(args: &[String]) -> Res {
    println!("{}", to_hex(load_keypair(args)?.pk.as_ref()));
    Ok(())
}

fn sign(args: &[String]) -> Res {
    let pos = positional(args);
    let manifest = pos.first().ok_or("which manifest? usage: winvski-sign sign <manifest.json>")?;
    let bytes = std::fs::read(manifest).map_err(|e| format!("read {manifest}: {e}"))?;
    // Refuse to sign something the manager would refuse to parse anyway.
    std::str::from_utf8(&bytes).map_err(|_| "manifest is not UTF-8")?;
    let kp = load_keypair(args)?;
    let sig = kp.sk.sign(&bytes, None);
    kp.pk.verify(&bytes, &sig).map_err(|_| "self-check of the fresh signature failed")?;
    let out = flag(args, "--out").map(PathBuf::from).unwrap_or_else(|| sig_path(Path::new(manifest)));
    std::fs::write(&out, format!("{}\n", to_hex(sig.as_ref()))).map_err(|e| format!("write {}: {e}", out.display()))?;
    eprintln!("signed {} -> {}", manifest, out.display());
    eprintln!("public key {}", to_hex(kp.pk.as_ref()));
    Ok(())
}

fn verify(args: &[String]) -> Res {
    let pos = positional(args);
    let manifest = pos.first().ok_or("which manifest? usage: winvski-sign verify <manifest.json>")?;
    let bytes = std::fs::read(manifest).map_err(|e| format!("read {manifest}: {e}"))?;
    let sig_file = flag(args, "--sig").map(PathBuf::from).unwrap_or_else(|| sig_path(Path::new(manifest)));
    let sig_hex = std::fs::read_to_string(&sig_file).map_err(|e| format!("read {}: {e}", sig_file.display()))?;
    let sig = from_hex(sig_hex.trim())
        .and_then(|b| Signature::from_slice(&b).ok())
        .ok_or("signature file is not a hex ed25519 signature")?;
    let pub_arg = flag(args, "--pub").unwrap_or_else(|| {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        here.join("../../apps/winvski/keys/manifest.pub").display().to_string()
    });
    let pub_hex = if from_hex(pub_arg.trim()).is_some_and(|b| b.len() == 32) {
        pub_arg
    } else {
        std::fs::read_to_string(&pub_arg).map_err(|e| format!("read {pub_arg}: {e}"))?
    };
    let pk = from_hex(pub_hex.trim())
        .and_then(|b| PublicKey::from_slice(&b).ok())
        .ok_or("public key is not a hex ed25519 key")?;
    pk.verify(&bytes, &sig).map_err(|_| "BAD signature".to_string())?;
    println!("good signature");
    Ok(())
}

fn hash(args: &[String]) -> Res {
    if args.is_empty() {
        return Err("usage: winvski-sign hash <file>...".into());
    }
    for file in args {
        let bytes = std::fs::read(file).map_err(|e| format!("read {file}: {e}"))?;
        let digest = Sha256::digest(&bytes);
        println!("{}  {}  {}", to_hex(&digest), bytes.len(), file);
    }
    Ok(())
}

fn sig_path(manifest: &Path) -> PathBuf {
    let mut s = manifest.as_os_str().to_owned();
    s.push(".sig");
    PathBuf::from(s)
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}
