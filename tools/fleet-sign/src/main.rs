use base64::Engine;
use clap::{Parser, Subcommand};
use ring::rand::SystemRandom;
use ring::signature::{self, Ed25519KeyPair, KeyPair};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

const ENVELOPE_FORMAT: &str = "xkeen-fleet-envelope/1";
const SIGNATURE_DOMAIN_PREFIX: &[u8] = b"xkeen-fleet-v1\n";

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct FleetEnvelope {
    format: String,
    key_id: String,
    payload: String,
    sig: String,
}

#[derive(Parser)]
#[command(name = "fleet-sign", about = "Ed25519 manifest signer for XKeen Route Fleet")]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Generate a new Ed25519 PKCS#8 private key and base64 public key
    Keygen {
        /// Output path for private key (*.pkcs8 / *.fleet.key)
        #[arg(long)]
        out_key: PathBuf,
        /// Output path for base64 public key
        #[arg(long)]
        out_pub: PathBuf,
        /// Overwrite existing private key file
        #[arg(long, default_value_t = false)]
        force: bool,
    },
    /// Sign a JSON manifest payload into an xkeen-fleet-envelope/1 file
    Sign {
        /// Path to PKCS#8 private key
        #[arg(long)]
        key: PathBuf,
        /// Key identifier (key_id)
        #[arg(long)]
        key_id: String,
        /// Path to input manifest JSON payload
        #[arg(long)]
        payload: PathBuf,
        /// Output path for signed envelope JSON
        #[arg(long)]
        out: PathBuf,
    },
    /// Verify a signed envelope JSON against a base64 public key
    Verify {
        /// Path to base64 public key file
        #[arg(long)]
        pubkey: PathBuf,
        /// Path to signed envelope JSON
        #[arg(long)]
        envelope: PathBuf,
    },
}

fn run_keygen(out_key: &PathBuf, out_pub: &PathBuf, force: bool) -> Result<(), String> {
    use std::io::Write;

    let rng = SystemRandom::new();
    let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng)
        .map_err(|_| "Failed to generate Ed25519 keypair".to_string())?;
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref())
        .map_err(|_| "Failed to parse generated PKCS#8".to_string())?;

    if let Some(p) = out_key.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(p).map_err(|e| format!("mkdir {}: {e}", p.display()))?;
    }
    if let Some(p) = out_pub.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(p).map_err(|e| format!("mkdir {}: {e}", p.display()))?;
    }

    let mut opts = fs::OpenOptions::new();
    opts.write(true);
    if force {
        opts.create(true).truncate(true);
    } else {
        opts.create_new(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut key_file = opts.open(out_key).map_err(|e| {
        if !force && e.kind() == std::io::ErrorKind::AlreadyExists {
            format!(
                "Refusing to overwrite existing private key {} (pass --force to overwrite)",
                out_key.display()
            )
        } else {
            format!("create {}: {e}", out_key.display())
        }
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(out_key, fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("chmod 0600 {}: {e}", out_key.display()))?;
    }
    key_file
        .write_all(pkcs8.as_ref())
        .map_err(|e| format!("write {}: {e}", out_key.display()))?;
    key_file
        .sync_all()
        .map_err(|e| format!("sync {}: {e}", out_key.display()))?;

    let pub_b64 = base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref());
    fs::write(out_pub, format!("{pub_b64}\n"))
        .map_err(|e| format!("write {}: {e}", out_pub.display()))?;
    println!("Generated key: {}\nPublic key ({}): {pub_b64}", out_key.display(), out_pub.display());
    Ok(())
}

fn sign_bytes(pkcs8_bytes: &[u8], key_id: &str, payload_bytes: &[u8]) -> Result<Vec<u8>, String> {
    // Validate JSON syntax before signing
    let _: serde_json::Value = serde_json::from_slice(payload_bytes)
        .map_err(|e| format!("Payload is not valid JSON: {e}"))?;
    let kp = Ed25519KeyPair::from_pkcs8(pkcs8_bytes)
        .map_err(|_| "Invalid Ed25519 PKCS#8 private key".to_string())?;

    let mut msg = Vec::with_capacity(SIGNATURE_DOMAIN_PREFIX.len() + payload_bytes.len());
    msg.extend_from_slice(SIGNATURE_DOMAIN_PREFIX);
    msg.extend_from_slice(payload_bytes);
    let sig = kp.sign(&msg);

    let b64 = base64::engine::general_purpose::STANDARD;
    let envelope = FleetEnvelope {
        format: ENVELOPE_FORMAT.to_string(),
        key_id: key_id.to_string(),
        payload: b64.encode(payload_bytes),
        sig: b64.encode(sig.as_ref()),
    };
    serde_json::to_vec_pretty(&envelope).map_err(|e| format!("serialize envelope: {e}"))
}

fn verify_bytes(pubkey_b64: &str, envelope_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let env: FleetEnvelope = serde_json::from_slice(envelope_bytes)
        .map_err(|e| format!("Invalid envelope JSON: {e}"))?;
    if env.format != ENVELOPE_FORMAT {
        return Err(format!("Unsupported format: {}", env.format));
    }
    let b64 = base64::engine::general_purpose::STANDARD;
    let pub_bytes = b64
        .decode(pubkey_b64.trim())
        .map_err(|e| format!("Invalid base64 pubkey: {e}"))?;
    if pub_bytes.len() != 32 {
        return Err(format!(
            "Invalid Ed25519 pubkey length: {} (expected 32)",
            pub_bytes.len()
        ));
    }
    let payload_bytes = b64
        .decode(env.payload.trim())
        .map_err(|e| format!("Invalid base64 payload: {e}"))?;
    let sig_bytes = b64
        .decode(env.sig.trim())
        .map_err(|e| format!("Invalid base64 sig: {e}"))?;
    if sig_bytes.len() != 64 {
        return Err(format!(
            "Invalid Ed25519 signature length: {} (expected 64)",
            sig_bytes.len()
        ));
    }

    let mut msg = Vec::with_capacity(SIGNATURE_DOMAIN_PREFIX.len() + payload_bytes.len());
    msg.extend_from_slice(SIGNATURE_DOMAIN_PREFIX);
    msg.extend_from_slice(&payload_bytes);

    let pk = signature::UnparsedPublicKey::new(&signature::ED25519, &pub_bytes);
    pk.verify(&msg, &sig_bytes)
        .map_err(|_| "Ed25519 signature verification FAILED".to_string())?;
    let _: serde_json::Value = serde_json::from_slice(&payload_bytes)
        .map_err(|e| format!("Verified payload is not valid JSON: {e}"))?;
    Ok(payload_bytes)
}

fn main() {
    let cli = Cli::parse();
    let res = match cli.command {
        Commands::Keygen {
            out_key,
            out_pub,
            force,
        } => run_keygen(&out_key, &out_pub, force),
        Commands::Sign {
            key,
            key_id,
            payload,
            out,
        } => (|| -> Result<(), String> {
            let pkcs8 = fs::read(&key).map_err(|e| format!("read {}: {e}", key.display()))?;
            let payload_bytes =
                fs::read(&payload).map_err(|e| format!("read {}: {e}", payload.display()))?;
            let signed = sign_bytes(&pkcs8, &key_id, &payload_bytes)?;
            if let Some(p) = out.parent().filter(|p| !p.as_os_str().is_empty()) {
                fs::create_dir_all(p).map_err(|e| format!("mkdir {}: {e}", p.display()))?;
            }
            fs::write(&out, &signed).map_err(|e| format!("write {}: {e}", out.display()))?;
            println!("Signed manifest written to {}", out.display());
            Ok(())
        })(),
        Commands::Verify { pubkey, envelope } => (|| -> Result<(), String> {
            let pub_b64 =
                fs::read_to_string(&pubkey).map_err(|e| format!("read {}: {e}", pubkey.display()))?;
            let env_bytes =
                fs::read(&envelope).map_err(|e| format!("read {}: {e}", envelope.display()))?;
            let payload = verify_bytes(&pub_b64, &env_bytes)?;
            println!("OK: valid Ed25519 signature ({} payload bytes)", payload.len());
            Ok(())
        })(),
    };

    if let Err(e) = res {
        eprintln!("ERROR: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_round_trip_and_golden_fixture() {
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_b64 = base64::engine::general_purpose::STANDARD.encode(kp.public_key().as_ref());

        let payload = br#"{"schema":1,"fleet_id":"rt","manifest_version":1}"#;
        let env = sign_bytes(pkcs8.as_ref(), "k1", payload).unwrap();
        let verified = verify_bytes(&pub_b64, &env).unwrap();
        assert_eq!(verified, payload);

        let fixture_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("tests")
            .join("fixtures")
            .join("fleet");
        let pub_path = fixture_dir.join("golden.pub");
        let env_path = fixture_dir.join("golden_envelope.json");
        if pub_path.exists() && env_path.exists() {
            let g_pub = fs::read_to_string(&pub_path).unwrap();
            let g_env = fs::read(&env_path).unwrap();
            let g_payload = verify_bytes(&g_pub, &g_env).expect("golden fixture must verify");
            assert!(!g_payload.is_empty());
        }
    }

    #[test]
    fn regression_bug_017_keygen_permissions_no_overwrite_and_verify_validation() {
        let dir = std::env::temp_dir().join(format!(
            "fleet-sign-bug017-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&dir).unwrap();
        let key_path = dir.join("fleet.key");
        let pub_path = dir.join("fleet.pub");

        run_keygen(&key_path, &pub_path, false).expect("initial keygen must succeed");
        let orig_key = fs::read(&key_path).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&key_path).unwrap().permissions().mode();
            assert_eq!(mode & 0o077, 0, "private key must be 0600, got {:o}", mode);
        }

        // Second keygen without --force must fail and preserve original key
        let err = run_keygen(&key_path, &pub_path, false).expect_err("must refuse overwrite");
        assert!(err.contains("--force"), "unexpected error: {err}");
        assert_eq!(fs::read(&key_path).unwrap(), orig_key);

        // With --force it must succeed
        run_keygen(&key_path, &pub_path, true).expect("keygen with --force must succeed");

        // verify_bytes length and JSON validation
        let b64 = base64::engine::general_purpose::STANDARD;
        let rng = SystemRandom::new();
        let pkcs8 = Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
        let kp = Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap();
        let pub_b64 = b64.encode(kp.public_key().as_ref());
        let valid_env = sign_bytes(pkcs8.as_ref(), "k1", br#"{"ok":true}"#).unwrap();

        let short_pub = b64.encode([1u8; 16]);
        let pub_err = verify_bytes(&short_pub, &valid_env).unwrap_err();
        assert!(pub_err.contains("expected 32"), "unexpected pubkey err: {pub_err}");

        let mut bad_sig_env: FleetEnvelope = serde_json::from_slice(&valid_env).unwrap();
        bad_sig_env.sig = b64.encode([2u8; 32]);
        let sig_err = verify_bytes(&pub_b64, &serde_json::to_vec(&bad_sig_env).unwrap()).unwrap_err();
        assert!(sig_err.contains("expected 64"), "unexpected sig err: {sig_err}");

        // Valid Ed25519 signature over non-JSON payload must be rejected
        let raw_non_json = b"not-json-at-all";
        let mut msg = Vec::with_capacity(SIGNATURE_DOMAIN_PREFIX.len() + raw_non_json.len());
        msg.extend_from_slice(SIGNATURE_DOMAIN_PREFIX);
        msg.extend_from_slice(raw_non_json);
        let sig = kp.sign(&msg);
        let non_json_env = FleetEnvelope {
            format: ENVELOPE_FORMAT.to_string(),
            key_id: "k1".to_string(),
            payload: b64.encode(raw_non_json),
            sig: b64.encode(sig.as_ref()),
        };
        let json_err = verify_bytes(&pub_b64, &serde_json::to_vec(&non_json_env).unwrap()).unwrap_err();
        assert!(json_err.contains("not valid JSON"), "unexpected json err: {json_err}");

        let _ = fs::remove_dir_all(&dir);
    }
}
