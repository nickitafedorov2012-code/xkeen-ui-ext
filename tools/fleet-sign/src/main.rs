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

fn run_keygen(out_key: &PathBuf, out_pub: &PathBuf) -> Result<(), String> {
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

    fs::write(out_key, pkcs8.as_ref())
        .map_err(|e| format!("write {}: {e}", out_key.display()))?;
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
    let payload_bytes = b64
        .decode(env.payload.trim())
        .map_err(|e| format!("Invalid base64 payload: {e}"))?;
    let sig_bytes = b64
        .decode(env.sig.trim())
        .map_err(|e| format!("Invalid base64 sig: {e}"))?;

    let mut msg = Vec::with_capacity(SIGNATURE_DOMAIN_PREFIX.len() + payload_bytes.len());
    msg.extend_from_slice(SIGNATURE_DOMAIN_PREFIX);
    msg.extend_from_slice(&payload_bytes);

    let pk = signature::UnparsedPublicKey::new(&signature::ED25519, &pub_bytes);
    pk.verify(&msg, &sig_bytes)
        .map_err(|_| "Ed25519 signature verification FAILED".to_string())?;
    Ok(payload_bytes)
}

fn main() {
    let cli = Cli::parse();
    let res = match cli.command {
        Commands::Keygen { out_key, out_pub } => run_keygen(&out_key, &out_pub),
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
}
