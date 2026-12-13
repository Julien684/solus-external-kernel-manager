//! Signature UEFI (Secure Boot) des noyaux externes.
//!
//! Le firmware refuse de démarrer un `vmlinuz`/`initrd` non signé par une clé
//! présente dans sa base `db` (ou une MOK). Les noyaux CachyOS/Zen/Liquorix et
//! kernel.org arrivent **non signés** : avec Secure Boot actif, le démarrage
//! s'arrête sur « Secure Boot Violation / Invalid signature detected ».
//!
//! Ce module signe les binaires avec `sbsign` (paquet Solus `sbsigntools`) et
//! vérifie la signature avec `sbverify`. Il ne crée ni n'enrôle de clé :
//! l'enrôlement dans le firmware reste une opération explicite de
//! l'utilisateur (mode Setup / mokutil).
//!
//! Rien n'est fait quand Secure Boot est inactif, sauf politique `always`.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Politique de signature choisie par l'utilisateur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignPolicy {
    /// Signer seulement si Secure Boot est actif (défaut).
    Auto,
    /// Toujours signer (même Secure Boot désactivé — utile pour préparer).
    Always,
    /// Ne jamais signer, même avec Secure Boot actif (le noyau ne démarrera pas).
    Never,
}

impl SignPolicy {
    pub fn label(self) -> &'static str {
        match self {
            SignPolicy::Auto => "automatique (si Secure Boot actif)",
            SignPolicy::Always => "toujours",
            SignPolicy::Never => "jamais",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" | "automatique" => Some(SignPolicy::Auto),
            "always" | "toujours" => Some(SignPolicy::Always),
            "never" | "jamais" => Some(SignPolicy::Never),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            SignPolicy::Auto => "auto",
            SignPolicy::Always => "always",
            SignPolicy::Never => "never",
        }
    }
    /// Faut-il signer, sachant l'état de Secure Boot (`None` = pas d'EFI) ?
    pub fn should_sign(self, secure_boot: Option<bool>) -> bool {
        match self {
            SignPolicy::Always => true,
            SignPolicy::Never => false,
            SignPolicy::Auto => secure_boot.unwrap_or(false),
        }
    }
}

/// Installe `sbsigntools` via eopkg (action explicite de l'utilisateur).
pub fn install_sbsigntools(password: &str) -> Result<(), String> {
    let (code, out, err) = crate::sysutil::run_sudo(password, "eopkg", &["install", "-y", "sbsigntools"]);
    if code != 0 {
        return Err(format!(
            "installation de sbsigntools impossible (code {}) : {}",
            code,
            err.lines().last().unwrap_or("").trim()
        ));
    }
    if !sbsign_available() {
        return Err(format!(
            "eopkg s'est terminé sans erreur mais `sbsign` reste introuvable (sortie : {})",
            out.trim().lines().last().unwrap_or("")
        ));
    }
    Ok(())
}

/// Crée la paire clé/certificat dans [`key_dir`] (sans privilège root).
pub fn create_key() -> Result<SigningKey, String> {
    create_key_in(&key_dir())
}

/// Variante testable : crée la paire dans un répertoire donné.
pub fn create_key_in(dir: &Path) -> Result<SigningKey, String> {
    let dir = dir.to_path_buf();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{} : {}", dir.display(), e))?;
    let key = dir.join("signing.key");
    let cert = dir.join("signing.crt");
    if key.exists() || cert.exists() {
        return Err(format!(
            "une clé existe déjà dans {} (supprimez signing.key/signing.crt pour en refaire une)",
            dir.display()
        ));
    }
    let out = Command::new("openssl")
        .args([
            "req", "-new", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "3650",
        ])
        .arg("-keyout")
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .args(["-subj", "/CN=Solus External Kernel Manager/"])
        .output()
        .map_err(|e| format!("openssl introuvable : {}", e))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "openssl a échoué : {}",
            err.lines().last().unwrap_or("").trim()
        ));
    }
    // Clé privée lisible par l'utilisateur seulement.
    let _ = std::fs::set_permissions(&key, std::os::unix::fs::PermissionsExt::from_mode(0o600));
    if !key.exists() || !cert.exists() {
        return Err("openssl s'est terminé sans produire la clé/le certificat".into());
    }
    Ok(SigningKey { key, cert })
}

/// Politique persistée (fichier texte dans le dossier d'état).
pub fn read_policy() -> SignPolicy {
    std::fs::read_to_string(policy_path())
        .ok()
        .and_then(|s| SignPolicy::parse(&s))
        .unwrap_or(SignPolicy::Auto)
}

/// Écrit la politique (best-effort ; l'échec laisse la valeur par défaut).
pub fn write_policy(p: SignPolicy) {
    let _ = std::fs::write(policy_path(), format!("{}\n", p.as_str()));
}

fn policy_path() -> PathBuf {
    crate::sysutil::state_dir().join("sign_policy")
}

/// Paire clé privée / certificat utilisée par `sbsign`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SigningKey {
    pub key: PathBuf,
    pub cert: PathBuf,
}

/// Répertoire où l'application cherche (et où l'utilisateur dépose) sa clé.
pub fn key_dir() -> PathBuf {
    crate::sysutil::home_dir().join(".config/solus-external-kernel-manager/secureboot")
}

/// Emplacements candidats, dans l'ordre :
///   1. variables d'environnement `SEKM_SIGN_KEY` / `SEKM_SIGN_CERT` ;
///   2. `~/.config/solus-external-kernel-manager/secureboot/{signing.key,signing.crt}` ;
///   3. clés sbctl par défaut (`/var/lib/sbctl/keys/db/db.key` + `db.pem`).
pub fn candidate_keys() -> Vec<SigningKey> {
    let mut out = Vec::new();
    if let (Ok(k), Ok(c)) = (
        std::env::var("SEKM_SIGN_KEY"),
        std::env::var("SEKM_SIGN_CERT"),
    ) {
        if !k.is_empty() && !c.is_empty() {
            out.push(SigningKey {
                key: PathBuf::from(k),
                cert: PathBuf::from(c),
            });
        }
    }
    let d = key_dir();
    out.push(SigningKey {
        key: d.join("signing.key"),
        cert: d.join("signing.crt"),
    });
    out.push(SigningKey {
        key: PathBuf::from("/var/lib/sbctl/keys/db/db.key"),
        cert: PathBuf::from("/var/lib/sbctl/keys/db/db.pem"),
    });
    out
}

/// Première paire dont les deux fichiers existent.
pub fn find_key() -> Option<SigningKey> {
    candidate_keys().into_iter().find(|k| k.key.exists() && k.cert.exists())
}

/// Secure Boot est-il actif ?
///
/// `Some(true/false)` si le firmware expose la variable EFI `SecureBoot`,
/// `None` si la machine n'est pas en EFI (ou variable illisible).
pub fn secure_boot_enabled() -> Option<bool> {
    const VAR: &str = "/sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";
    if let Ok(bytes) = std::fs::read(VAR) {
        // Les 4 premiers octets sont les attributs EFI, la valeur suit.
        if bytes.len() >= 5 {
            return Some(bytes[4] == 1);
        }
    }
    // Repli : mokutil, quand il est installé (sortie « SecureBoot enabled »).
    if let Ok(o) = Command::new("mokutil").arg("--sb-state").output() {
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
            if s.contains("secureboot enabled") {
                return Some(true);
            }
            if s.contains("secureboot disabled") {
                return Some(false);
            }
        }
    }
    None
}

/// `sbsign` est-il disponible ?
pub fn sbsign_available() -> bool {
    which("sbsign")
}

/// `sbverify` est-il disponible ?
pub fn sbverify_available() -> bool {
    which("sbverify")
}

fn which(bin: &str) -> bool {
    Command::new("which")
        .arg(bin)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Commande `sbsign` (sans exécution) : signe `src` vers `dst`.
pub fn sbsign_args(key: &SigningKey, src: &Path, dst: &Path) -> Vec<String> {
    vec![
        "--key".into(),
        key.key.display().to_string(),
        "--cert".into(),
        key.cert.display().to_string(),
        "--output".into(),
        dst.display().to_string(),
        src.display().to_string(),
    ]
}

/// `CN` d'un DN, quel que soit le séparateur (`/CN=x/O=y` ou `CN=x,O=y`).
pub fn cn_of(dn: &str) -> Option<String> {
    for part in dn.split(['/', ',']) {
        let p = part.trim();
        if let Some(v) = p.strip_prefix("CN=") {
            let v = v.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// Sujet du certificat (`CN=…`), via `openssl x509`.
pub fn cert_subject(cert: &Path) -> Option<String> {
    let out = Command::new("openssl")
        .args(["x509", "-in"])
        .arg(cert)
        .args(["-noout", "-subject", "-nameopt", "RFC2253"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    cn_of(s.trim().strip_prefix("subject=")?.trim())
}

/// `CN` des signataires présents dans un fichier, d'après `sbverify --list`.
///
/// `sbverify --cert` ne contrôle que la PREMIÈRE signature : inutilisable
/// pour savoir si c'est déjà NOTRE certificat qui a signé (un noyau CachyOS
/// arrive signé par CachyOS, la nôtre vient ensuite).
pub fn signed_subjects(file: &Path) -> Vec<String> {
    let out = match Command::new("sbverify").arg("--list").arg(file).output() {
        Ok(o) if o.status.success() => o,
        _ => return Vec::new(),
    };
    let s = String::from_utf8_lossy(&out.stdout);
    s.lines()
        .filter_map(|l| l.trim().strip_prefix("- subject:"))
        .filter_map(cn_of)
        .collect()
}

/// Le fichier porte-t-il déjà une signature de CE certificat ?
pub fn already_signed_by(cert: &Path, file: &Path) -> bool {
    match cert_subject(cert) {
        Some(cn) => signed_subjects(file).iter().any(|s| s == &cn),
        None => false,
    }
}

/// Vérifie qu'un fichier porte bien une signature (code 0 de `sbverify`).
pub fn verify_signed(cert: &Path, file: &Path) -> bool {
    if !sbverify_available() {
        return false;
    }
    Command::new("sbverify")
        .arg("--cert")
        .arg(cert)
        .arg(file)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// État lisible de la chaîne de signature (affiché dans l'UI et le journal).
pub fn describe_state() -> String {
    let sb = match secure_boot_enabled() {
        Some(true) => "actif".to_string(),
        Some(false) => "désactivé".to_string(),
        None => "non EFI / inconnu".to_string(),
    };
    let tool = if sbsign_available() {
        "sbsign présent"
    } else {
        "sbsign ABSENT (sudo eopkg install sbsigntools)"
    };
    let key = match find_key() {
        Some(k) => format!("clé {}", k.cert.display()),
        None => format!(
            "aucune clé dans {} (signing.key + signing.crt)",
            key_dir().display()
        ),
    };
    format!("Secure Boot : {} | {} | {}", sb, tool, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_should_sign() {
        assert!(SignPolicy::Always.should_sign(Some(false)));
        assert!(SignPolicy::Always.should_sign(None));
        assert!(!SignPolicy::Never.should_sign(Some(true)));
        // Auto suit l'état du firmware.
        assert!(SignPolicy::Auto.should_sign(Some(true)));
        assert!(!SignPolicy::Auto.should_sign(Some(false)));
        // Pas d'EFI → rien à faire en automatique.
        assert!(!SignPolicy::Auto.should_sign(None));
    }

    #[test]
    fn policy_parse_roundtrip() {
        for p in [SignPolicy::Auto, SignPolicy::Always, SignPolicy::Never] {
            assert_eq!(SignPolicy::parse(p.as_str()), Some(p));
        }
        assert_eq!(SignPolicy::parse("TOUJOURS"), Some(SignPolicy::Always));
        assert_eq!(SignPolicy::parse("nimporte"), None);
    }

    #[test]
    fn sbsign_args_shape() {
        let k = SigningKey {
            key: PathBuf::from("/k/signing.key"),
            cert: PathBuf::from("/k/signing.crt"),
        };
        let a = sbsign_args(&k, Path::new("/boot/vmlinuz"), Path::new("/tmp/vmlinuz.signed"));
        assert_eq!(a[0], "--key");
        assert_eq!(a[1], "/k/signing.key");
        assert_eq!(a[2], "--cert");
        assert_eq!(a[3], "/k/signing.crt");
        assert_eq!(a[4], "--output");
        assert_eq!(a[5], "/tmp/vmlinuz.signed");
        assert_eq!(a[6], "/boot/vmlinuz");
    }

    #[test]
    fn cn_parsing_both_formats() {
        assert_eq!(
            cn_of("/CN=SEKM Secure Boot Test/O=X").as_deref(),
            Some("SEKM Secure Boot Test")
        );
        assert_eq!(
            cn_of("CN=SEKM Secure Boot Test").as_deref(),
            Some("SEKM Secure Boot Test")
        );
        // Ordre des composants variable (DN RFC2253 vs affichage sbverify).
        assert_eq!(
            cn_of("O=CachyOS/CN=CachyOS EAC CA"),
            Some("CachyOS EAC CA".into())
        );
        assert_eq!(cn_of("O=CachyOS"), None);
        assert_eq!(cn_of("CN="), None);
    }

    #[test]
    fn create_key_writes_key_and_cert() {
        let tmp = std::env::temp_dir().join(format!("sekm-key-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let k = create_key_in(&tmp).expect("clé créée");
        assert!(k.key.exists() && k.cert.exists());
        // Une seconde création est refusée (pas d'écrasement silencieux).
        assert!(create_key_in(&tmp).is_err());
        // Le certificat est lisible par openssl et son CN est celui attendu.
        if let Some(cn) = cert_subject(&k.cert) {
            assert_eq!(cn, "Solus External Kernel Manager");
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn key_dir_is_under_config() {
        let d = key_dir().to_string_lossy().to_string();
        assert!(d.contains(".config/solus-external-kernel-manager/secureboot"));
    }

    #[test]
    fn key_candidates_include_defaults() {
        let c = candidate_keys();
        assert!(c.iter().any(|k| k.key.ends_with("signing.key")));
        assert!(c.iter().any(|k| k.key == Path::new("/var/lib/sbctl/keys/db/db.key")));
    }
}
