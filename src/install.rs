//! Installation / suppression des noyaux externes (CachyOS, Zen, Liquorix)
//! sur Solus.
//!
//! Étapes d'installation d'un paquet `.pkg.tar.zst` (identiques pour les
//! trois noyaux, ils sont tous des paquets pacman « standard ») :
//!   1. `sudo tar` (`-I zstd`) pour extraire `usr/lib/modules/<ver>` →
//!      `/lib/modules/<ver>` (merged-usr : extrait directement sous `/`).
//!   2. `depmod <ver>` : le paquet ne contient PAS `modules.dep` /
//!      `modules.alias` (produits par le post-install pacman, qu'on ne joue
//!      pas) ; sans eux `dracut` refuse de démarrer. Étape bloquante.
//!   3. Extraction + copie du `vmlinuz` du paquet vers `/boot/EFI/<vendor>/kernel-<ver>`.
//!      Le chemin du vmlinuz DANS le paquet dépend du noyau :
//!        - CachyOS  : `usr/lib/modules/<ver>/vmlinuz`
//!        - Zen / Liquorix : `boot/vmlinuz-<ver>`
//!   4. `dracut --kver <ver>` pour générer l'initrd
//!      → `/boot/EFI/<vendor>/initrd-<ver>`.
//!   5. Écriture de l'entrée systemd-boot `/boot/loader/entries/ext-<ver>.conf`
//!      (mêmes `options` que l'entrée Solus — root PARTUUID, console, …).
//!   6. `sync`.
//!
//! La partition /boot est montée via `sudo clr-boot-manager mount-boot`
//! (idempotent si déjà montée).

use std::fs;
use std::path::Path;

use crate::repo::{KernelKind, PkgLayout, discover_pkg_layout};
use crate::sysutil::{KernelPaths, log, mentions_kernel_version, run_sudo};

/// Ouvre (en montant au besoin) la partition /boot.
pub fn ensure_boot_mounted(password: &str) -> Result<(), String> {
    // Déjà montée ?
    let mounted = fs::read_to_string("/proc/mounts")
        .map(|m| m.lines().any(|l| l.split_whitespace().nth(1) == Some("/boot")))
        .unwrap_or(false);
    if !mounted {
        log("Montage de /boot via clr-boot-manager …");
        let (code, _out, err) = run_sudo(password, "clr-boot-manager", &["mount-boot"]);
        if !mounted_after() {
            return Err(format!("Impossible de monter /boot (code {}): {}", code, err.trim()));
        }
    }
    Ok(())
}

fn mounted_after() -> bool {
    fs::read_to_string("/proc/mounts")
        .map(|m| m.lines().any(|l| l.split_whitespace().nth(1) == Some("/boot")))
        .unwrap_or(false)
}

/// Installe le paquet (déjà téléchargé et vérifié) du noyau `kernel_version`.
///
/// La structure interne du paquet (dossier modules + vmlinuz) est
/// **découverte** depuis l'archive plutôt que déduite du nom : le nom du
/// dossier `usr/lib/modules/<NAME>` fait foi d'identité du noyau et le
/// `vmlinuz` peut vivre dans `usr/lib/modules/<NAME>/vmlinuz` (CachyOS,
/// Liquorix) ou `boot/vmlinuz-<NAME>` (Zen).
///
/// `kind` sert au titre de boot. `step` est appelé avec (étape, texte) à chaque
/// phase — le thread UI doit le rediriger vers la barre de progression.
pub fn install_kernel(
    password: &str,
    pkg_path: &Path,
    kernel_version: &str,
    kind: KernelKind,
    step: &dyn Fn(u32, &str),
) -> Result<String, String> {
    // 0. Découverte de la structure interne (dossier modules + vmlinuz).
    step(0, "Analyse de la structure du paquet …");
    let layout: PkgLayout = match discover_pkg_layout(pkg_path) {
        Ok(l) => l,
        Err(e) => return Err(format!("Structure du paquet illisible : {}", e)),
    };
    // `k` = nom du dossier modules = identité du noyau (uname -r).
    let k = &layout.mod_dir;
    let kp = KernelPaths::for_kernel(k, kind);

    // 1. /boot monté ?
    step(1, "Vérification du montage de /boot …");
    ensure_boot_mounted(password)?;

    // 2. Extraction des modules dans /lib/modules/<k> (merged-usr).
    //
    // IMPORTANT : le membre dans le paquet s'appelle `usr/lib/modules/<k>`,
    // il faut donc extraire avec `-C /` (racine) et NON avec `-C /usr`.
    step(2, &format!("Extraction des modules /lib/modules/{} …", k));
    let member = format!("usr/lib/modules/{}", k);
    let (code, _out, err) = run_sudo(
        password,
        "tar",
        &[
            "-x",
            "-I",
            "zstd",
            "-f",
            pkg_path.to_str().ok_or("chemin invalide")?,
            "-C",
            "/",
            &member,
        ],
    );
    if code != 0 {
        return Err(format!(
            "Échec de l'extraction des modules (code {}): {}",
            code,
            err.lines().next().unwrap_or("")
        ));
    }
    // Garde : les modules DOIVENT exister au bon endroit avant de lancer dracut.
    if !kp.modules.exists() {
        return Err(format!(
            "les modules n'ont pas été extraits dans /lib/modules/{} (le noyau n'est pas au bon endroit). \
             Vérifiez le montage et la structure /lib -> usr/lib de la distribution, puis réessayez.",
            k
        ));
    }

    // 3. vmlinuz extrait du paquet vers un répertoire temporaire.
    // Le vmlinuz est dans le paquet ; son membre est découvert (`layout.vmlinuz`).
    // Numérotée 2 comme l'extraction des modules : la suite commune reprend à
    // 3 (`depmod`), pour ne pas sauter une étape dans la progression.
    step(2, "Extraction du vmlinuz du paquet …");
    let tmp = crate::sysutil::state_dir().join(format!("vmlinuz-{}", k));
    let _ = fs::remove_dir_all(&tmp);
    let _ = fs::create_dir_all(&tmp);
    let (code, _out, err) = run_sudo(
        password,
        "tar",
        &[
            "-x",
            "-I",
            "zstd",
            "-f",
            pkg_path.to_str().ok_or("chemin invalide")?,
            "-C",
            tmp.to_str().ok_or("chemin invalide")?,
            &layout.vmlinuz,
        ],
    );
    if code != 0 {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!(
            "Échec de l'extraction de vmlinuz (code {}): {}",
            code,
            err.lines().next().unwrap_or("")
        ));
    }
    let src_vmlinuz = tmp.join(&layout.vmlinuz);
    if !src_vmlinuz.exists() {
        let _ = fs::remove_dir_all(&tmp);
        return Err(format!(
            "vmlinuz introuvable après extraction (attendu : {})",
            src_vmlinuz.display()
        ));
    }

    // 3 à 7. Suite commune avec les noyaux compilés localement (voir
    // `finish_install`) : depmod, vmlinuz → /boot, dracut, entrée, sync.
    let res = finish_install(password, k, &src_vmlinuz, kind, kernel_version, step);
    let _ = fs::remove_dir_all(&tmp);
    res
}

/// Signe des fichiers de démarrage avec la clé Secure Boot de l'utilisateur,
/// via `sbsign`, puis vérifie la signature (`sbverify`).
///
/// **Seuls les `vmlinuz` sont signables** : `sbsign` exige un binaire PE et
/// refuse un initrd (« Invalid DOS header magic »). C'est cohérent avec le
/// fonctionnement de Secure Boot : le firmware vérifie le chargeur
/// (systemd-boot) et l'image noyau qu'il démarre, pas l'initrd chargé ensuite
/// par le noyau.
///
/// Nécessite root pour lire l'ESP montée et remplacer les fichiers sur place
/// (`sbsign` écrit une copie temporaire, réinstallée avec `install -m 0755`).
/// Retourne le nombre de fichiers effectivement signés (0 = déjà signés).
pub fn sign_paths(password: &str, files: &[&Path]) -> Result<usize, String> {
    if !crate::sign::sbsign_available() {
        return Err(
            "`sbsign` est absent : installez le paquet `sbsigntools` \
             (`sudo eopkg install sbsigntools`)."
                .to_string(),
        );
    }
    let key = crate::sign::find_key().ok_or_else(|| {
        format!(
            "aucune clé Secure Boot trouvée. Créez-en une dans {} :\n\
             mkdir -p {d} && cd {d} && \\\n\
             openssl req -new -x509 -newkey rsa:2048 -nodes -days 3650 \\\n\
               -keyout signing.key -out signing.crt -subj \"/CN=SEKM Secure Boot/\"\n\
             puis enrôlez signing.crt dans le firmware (mode Setup ou mokutil).",
            crate::sign::key_dir().display(),
            d = crate::sign::key_dir().display()
        )
    })?;

    if let Some(f) = files.iter().find(|f| !f.exists()) {
        return Err(format!("fichier à signer introuvable : {}", f.display()));
    }

    let mut signed = 0usize;
    for f in files {
        let name = f
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "fichier".into());
        // Idempotence : ne jamais empiler une seconde signature identique
        // (`sbsign` ajoute, il ne remplace pas).
        if crate::sign::already_signed_by(&key.cert, f) {
            log(&format!(
                "Déjà signé avec ce certificat, ignoré : {}",
                f.display()
            ));
            continue;
        }
        let out = crate::sysutil::state_dir().join(format!("{}.signed", name));
        let _ = fs::remove_file(&out);
        let args = crate::sign::sbsign_args(&key, f, &out);
        let argv: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let (code, _o, err) = run_sudo(password, "sbsign", &argv);
        if code != 0 {
            let _ = fs::remove_file(&out);
            return Err(format!(
                "sbsign a échoué sur {} (code {}): {}",
                f.display(),
                code,
                tail(&err)
            ));
        }
        let (code, _o, err) = run_sudo(
            password,
            "install",
            &[
                "-m",
                "0755",
                out.to_str().ok_or("chemin invalide")?,
                f.to_str().ok_or("chemin invalide")?,
            ],
        );
        let _ = fs::remove_file(&out);
        if code != 0 {
            return Err(format!(
                "réinstallation du fichier signé {} impossible : {}",
                f.display(),
                err.trim()
            ));
        }
        if !crate::sign::verify_signed(&key.cert, f) {
            return Err(format!(
                "la signature de {} n'a pas pu être vérifiée (clé/certificat incohérents ?)",
                f.display()
            ));
        }
        log(&format!("Signature Secure Boot : {} ✓", f.display()));
        signed += 1;
    }
    Ok(signed)
}

/// Signe le noyau et l'initrd d'un noyau externe déjà installé.
pub fn sign_installed_kernel(
    password: &str,
    kname: &str,
    kind: KernelKind,
) -> Result<usize, String> {
    ensure_boot_mounted(password)?;
    let kp = KernelPaths::for_kernel(kname, kind);
    // Uniquement le noyau : l'initrd n'est pas un binaire PE et n'est pas
    // vérifié par le firmware.
    sign_paths(password, &[&kp.vmlinuz])
}


/// Fin d'installation **commune** aux noyaux venus d'un paquet pacman et à
/// ceux compilés depuis kernel.org : à ce stade les modules sont déjà en place
/// dans `/lib/modules/<kname>` et le `vmlinuz` est un fichier du disque.
///
/// Étapes émises (numérotation partagée avec `install_kernel`) :
///   3. `depmod <kname>` (bloquant : dracut refuse sans `modules.dep`)
///   4. copie du vmlinuz → `/boot/EFI/<vendor>/kernel-<kname>`
///   5. `dracut --kver <kname>` → `/boot/EFI/<vendor>/initrd-<kname>`
///   6. entrée systemd-boot `/boot/loader/entries/ext-<kname>.conf`
///   7. `sync`
///
/// `kname` est le nom du dossier modules (= `uname -r` du noyau) et fait foi ;
/// `kernel_version` n'est que le libellé d'affichage (« 6.12.118-kernelorg »
/// côté compilation, version du dépôt côté pacman).
pub fn finish_install(
    password: &str,
    kname: &str,
    vmlinuz_src: &Path,
    kind: KernelKind,
    kernel_version: &str,
    step: &dyn Fn(u32, &str),
) -> Result<String, String> {
    let k = kname;
    let kp = KernelPaths::for_kernel(k, kind);

    // 2b. /boot monté — INDISPENSABLE et c'était le trou : sans ce montage,
    // `mkdir -p /boot/EFI/<vendor>` crée l'arborescence sur le FS RACINE
    // (`/boot` est un répertoire vide quand l'ESP n'est pas montée), le vmlinuz
    // et l'initrd y sont copiés, puis `tee /boot/loader/entries/…` échoue sur
    // « Aucun fichier ou dossier de ce nom ». Le chemin pacman le faisait,
    // `finish_install` non : tout noyau compilé échouait à la dernière étape.
    step(2, "Vérification du montage de /boot …");
    ensure_boot_mounted(password)?;
    if !std::path::Path::new("/boot/loader").is_dir() {
        return Err(
            "/boot est monté mais /boot/loader est absent : l'ESP ne contient pas \
             systemd-boot. Installation abandonnée avant toute copie."
                .to_string(),
        );
    }

    // 3. Tables de modules (modules.dep, modules.alias, …).
    // INDISPENSABLE avant dracut : les paquets n'en fournissent pas — ils sont
    // générés par le `depmod` du post-install pacman, qu'on n'exécute pas.
    step(3, &format!("depmod {} …", k));
    let (code, _out, err) = run_sudo(password, "depmod", &[k]);
    if code != 0 {
        return Err(format!(
            "depmod a échoué pour {} (code {}): {}",
            k,
            code,
            tail(&err)
        ));
    }
    let dep_path = kp.modules.join("modules.dep");
    if !dep_path.exists() {
        return Err(format!(
            "depmod n'a pas généré {} : l'initrd ne peut pas être construit",
            dep_path.display()
        ));
    }

    // 4. vmlinuz → /boot/EFI/<vendor>/
    step(4, "Copie du vmlinuz dans /boot …");
    if !vmlinuz_src.exists() {
        return Err(format!(
            "vmlinuz introuvable : {}",
            vmlinuz_src.display()
        ));
    }
    let boot_dir = kp.vmlinuz.parent().unwrap().to_path_buf();
    let (code, _out, err) = run_sudo(password, "mkdir", &["-p", boot_dir.to_str().ok_or("x")?]);
    if code != 0 {
        return Err(format!("mkdir {} : {}", boot_dir.display(), err.trim()));
    }
    let (code, _out, err) = run_sudo(
        password,
        "install",
        &[
            "-m",
            "0755",
            vmlinuz_src.to_str().ok_or("x")?,
            kp.vmlinuz.to_str().ok_or("x")?,
        ],
    );
    if code != 0 {
        return Err(format!(
            "Copie du vmlinuz impossible (code {}): {}",
            code,
            err.trim()
        ));
    }

    // 5. Initrd avec dracut (k = nom du dossier modules).
    let dp = std::path::Path::new("/usr/bin/dracut");
    if !dp.exists() {
        let _ = fs::remove_file(&kp.vmlinuz);
        return Err("le paquet `dracut` est requis pour générer l'initrd, mais il n'est pas installé. \
                    Sur Solus : `sudo eopkg install dracut`, puis réessayez."
            .to_string());
    }
    let dracut_msg = format!("Génération de l'initrd (dracut {}), c'est long …", k);
    step(5, &dracut_msg);
    let (code, _out, err) = run_sudo(
        password,
        "dracut",
        &["--force", "--kver", k, kp.initrd.to_str().ok_or("x")?],
    );
    if code != 0 {
        let _ = fs::remove_file(&kp.vmlinuz);
        return Err(format!("dracut a échoué (code {}): {}", code, tail(&err)));
    }
    if !kp.initrd.exists() {
        let _ = fs::remove_file(&kp.vmlinuz);
        return Err("l'initrd n'a pas été créée par dracut".into());
    }

    // 5b. Signature Secure Boot — avant l'entrée de boot, pour que celle-ci ne
    // désigne jamais un noyau que le firmware refusera. Échec = arrêt net.
    if crate::sign::read_policy().should_sign(crate::sign::secure_boot_enabled()) {
        step(5, &format!("Signature Secure Boot de {} …", k));
        if let Err(e) = sign_paths(password, &[&kp.vmlinuz]).map(|_| ()) {
            return Err(format!(
                "signature Secure Boot impossible : {}\n\
                 Secure Boot est actif : un noyau non signé ne démarrerait pas.",
                e
            ));
        }
    }

    // 6. Entrée systemd-boot.
    step(6, "Création de l'entrée de boot …");
    let options = solus_boot_options()
        .unwrap_or_else(|| "root=PARTUUID= rootflags=subvol=@ rw".into());
    // Les chemins dans l'entrée de boot sont relatifs à la racine ESP :
    // /boot/EFI/… → /EFI/…
    let linux_rel = kp.vmlinuz.to_string_lossy().replace("/boot/EFI/", "/EFI/");
    let initrd_rel = kp.initrd.to_string_lossy().replace("/boot/EFI/", "/EFI/");
    let entry = format!(
        "title {} {} (Solus)\nlinux {}\ninitrd {}\noptions {}\n",
        kind.boot_title(),
        kernel_version,
        linux_rel,
        initrd_rel,
        options
    );
    // Écrire via sudo tee.
    // `printf '%b'` interprète les `\n` échappés (escape_shell les produit).
    let (code, _out, err) = run_sudo(
        password,
        "sh",
        &[
            "-c",
            &format!(
                "printf '%b' '{}' | tee {} >/dev/null",
                escape_shell(&entry),
                kp.boot_entry.to_str().ok_or("x")?
            ),
        ],
    );
    if code != 0 {
        return Err(format!("Écriture de l'entrée boot impossible : {}", err.trim()));
    }

    // 7. sync.
    step(7, "sync …");
    let (code, _out, _err) = run_sudo(password, "sync", &[]);
    if code != 0 {
        return Err("sync a échoué".into());
    }

    // Registre d'installation : le nom du dossier modules fait foi du type,
    // même si le nom du dossier ne se devine pas (ex. `7.2.11-zen1-1-zen`).
    // On y stocke aussi la version d'affichage (utile pour marquer
    // « installée » dans la table des versions).
    crate::sysutil::record_install(k, kind, Some(kernel_version));

    step(8, "Terminé ✓");
    log(&format!("Noyau {} ({}) installé ✓", kernel_version, kind.label()));
    Ok(kp.boot_entry.to_string_lossy().to_string())
}

/// Récupère la ligne `options` d'une entrée Solus existante (pour réutiliser
/// root PARTUUID, keymap, splash, …).
fn solus_boot_options() -> Option<String> {
    let dir = "/boot/loader/entries";
    for e in fs::read_dir(dir).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if !name.starts_with("Solus") {
            continue;
        }
        if let Ok(content) = fs::read_to_string(e.path()) {
            for line in content.lines() {
                if let Some(rest) = line.strip_prefix("options ") {
                    return Some(rest.trim().to_string());
                }
            }
        }
    }
    None
}

fn tail(s: &str) -> String {
    let all: Vec<&str> = s.lines().collect();
    let start = all.len().saturating_sub(3);
    all[start..].join(" | ")
}

fn escape_shell(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "'\\''").replace('\n', "\\n")
}

/// Supprime un noyau externe non courant (fichiers + entrée boot).
pub fn remove_kernel(password: &str, kernel_version: &str) -> Result<(), String> {
    if kernel_version == crate::sysutil::running_kernel() {
        return Err("Impossible : c'est le noyau en cours d'exécution.".into());
    }
    ensure_boot_mounted(password)?;
    // Le type est lu dans le registre (source de vérité — les noms de
    // dossiers modules ne se devinent plus) ; repli sur la déduction legacy.
    let kind = crate::sysutil::registry_kind(kernel_version)
        .or_else(|| crate::sysutil::guess_kind(kernel_version))
        .unwrap_or(KernelKind::Zen);
    let kp = KernelPaths::for_kernel(kernel_version, kind);

    for f in [&kp.vmlinuz, &kp.initrd, &kp.boot_entry] {
        if f.exists() {
            let (code, _o, err) = run_sudo(password, "rm", &["-f", f.to_str().ok_or("x")?]);
            if code != 0 {
                return Err(format!("Suppression de {} : {}", f.display(), err.trim()));
            }
        }
    }
    // Balayage : fichiers laissés par une installation qui aurait employé un
    // autre nommage (ancien cachy-kernel-manager : ESP `kernel-cachyos.<kver>`,
    // entrée de boot `cachyos-<kver>.conf`). Sans ce balayage, la suppression
    // par chemins exacts les ignorerait silencieusement, laissant un noyau
    // orphelin et une entrée de boot démarrant un noyau sans modules.
    sweep_kernel_files(password, kernel_version, kind)?;
    let (code, _o, err) = run_sudo(password, "rm", &["-rf", kp.modules.to_str().ok_or("x")?]);
    if code != 0 {
        return Err(format!("Suppression /lib/modules/{} : {}", kernel_version, err.trim()));
    }
    crate::sysutil::forget_install(kernel_version);
    run_sudo(password, "sync", &[]);
    log(&format!("Noyau {} supprimé ✓", kernel_version));
    Ok(())
}

/// Supprime sous `/boot` tous les fichiers appartenant à `kernel_version`,
/// quel que soit le nommage employé à l'installation.
///
/// Complète la suppression par chemins exacts de `remove_kernel` : couvre les
/// fichiers installés par des outils anciens sous d'autres noms
/// (`cachy-kernel-manager` : ESP `kernel-cachyos.<kver>` + `initrd-cachyos.<kver>`,
/// entrée de boot `cachyos-<kver>.conf`). Sans ce balayage, la suppression par
/// chemins exacts les ignorerait silencieusement, laissant un noyau orphelin
/// et une entrée de boot démarrant un noyau sans modules.
///
/// Deux balayages, tous deux bornés au répertoire fournisseur du noyau :
///
/// 1. `/boot/EFI/<vendor>/` — tout fichier dont le nom contient `<kver>` en
///    jeton entier (`mentions_kernel_version`) ;
/// 2. `/boot/loader/entries/*.conf` — les entrées qui amorcent un fichier sous
///    `/EFI/<vendor>/` dont le chemin contient `<kver>` en jeton entier.
///    Les entrées Solus (`com.solus-project`) et les snapshots btrfsmgr ne
///    pointent jamais vers le répertoire fournisseur externe : elles ne
///    peuvent pas être attrapées.
fn sweep_kernel_files(password: &str, kver: &str, kind: KernelKind) -> Result<(), String> {
    let vendor = kind.vendor_dir();
    let efi_dir = format!("/boot/EFI/{}", vendor);
    let efi_ref = format!("/EFI/{}/", vendor);
    let mut doomed: Vec<String> = Vec::new();

    // 1. Répertoire EFI du fournisseur : noyau + initrd + signatures, quel
    // que soit le nommage.
    if let Ok(rd) = fs::read_dir(&efi_dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if mentions_kernel_version(&name, kver) {
                doomed.push(e.path().to_string_lossy().into_owned());
            }
        }
    }

    // 2. Entrées de boot pointant vers le répertoire fournisseur pour cette
    // version.
    if let Ok(rd) = fs::read_dir("/boot/loader/entries") {
        for e in rd.flatten() {
            let path = e.path();
            if path.extension().and_then(|s| s.to_str()) != Some("conf") {
                continue;
            }
            let Ok(content) = fs::read_to_string(&path) else {
                continue;
            };
            if entry_belongs_to_kernel(&content, kver, &efi_ref) {
                doomed.push(path.to_string_lossy().into_owned());
            }
        }
    }

    for f in &doomed {
        let (code, _o, err) = run_sudo(password, "rm", &["-f", f.as_str()]);
        if code != 0 {
            return Err(format!("Suppression de {} : {}", f, err.trim()));
        }
        log(&format!("Reste orphelin supprimé : {}", f));
    }
    Ok(())
}

/// Décision pure : cette entrée de boot appartient-elle à `kver` ?
///
/// Une entrée appartient ssi elle comporte une ligne `linux` ou `initrd`
/// pointant vers le répertoire EFI du fournisseur externe (`efi_ref`, ex.
/// `/EFI/com.cachyos/`) ET contenant `<kver>` en jeton entier dans son
/// chemin. La référence au fournisseur est le garde principal : les entrées
/// Solus et les snapshots btrfsmgr pointent ailleurs, donc jamais attrapées,
/// même si leur titre contient le même numéro de version.
fn entry_belongs_to_kernel(content: &str, kver: &str, efi_ref: &str) -> bool {
    content.lines().any(|l| {
        (l.starts_with("linux ") || l.starts_with("initrd "))
            && l.contains(efi_ref)
            && mentions_kernel_version(l, kver)
    })
}

/// Un noyau externe installé + celui en cours d'exécution.
pub struct InstalledKernel {
    /// Nom du dossier modules (= `uname -r` du noyau, ex.
    /// `7.2.11-zen1-1-zen`). Identifiant unique pour lister/supprimer.
    pub version: String,
    /// Version d'affichage issue du registre (celle du dépôt, ex.
    /// `7.2.11.zen1`) — sert à marquer « installée » dans la table.
    /// Égal à `version` pour les noyaux installés sans registre.
    pub display_version: String,
    pub running: bool,
    /// Type de noyau (CachyOS / Zen / Liquorix).
    pub kind: KernelKind,
    #[allow(dead_code)]
    pub path: KernelPaths,
}

/// Liste des noyaux externes installés (tous types) + celui en cours.
///
/// Le type de chaque noyau est lu dans le **registre d'installation**
/// (`~/.local/state/…/registry.json`, écrit à chaque install) ; les noyaux
/// installés par une ancienne version sans registre (ou non détectables)
/// retombent sur la déduction par nom de dossier.
pub fn list_installed() -> Vec<InstalledKernel> {
    let running = crate::sysutil::running_kernel();
    let registry = crate::sysutil::read_registry();
    crate::sysutil::installed_ext_kernels()
        .into_iter()
        .filter_map(|v| {
            let entry = registry.get(&v);
            let kind = entry
                .and_then(|e| KernelKind::from_label(e.kind.as_str()))
                .or_else(|| crate::sysutil::guess_kind(&v))?;
            let display_version = entry
                .and_then(|e| e.display.clone())
                .unwrap_or_else(|| v.clone());
            Some(InstalledKernel {
                path: KernelPaths::for_kernel(&v, kind),
                running: v == running,
                kind,
                version: v,
                display_version,
            })
        })
        .collect()
}

/// Liste des noyaux installés d'un type donné (par version-échantillon).
#[allow(dead_code)]
pub fn list_installed_kind(sample: &str) -> Vec<InstalledKernel> {
    let wanted = crate::sysutil::guess_kind(sample);
    list_installed().into_iter().filter(|k| {
        wanted.as_ref().map(|w| w == &k.kind).unwrap_or(true)
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::entry_belongs_to_kernel;

    const CACHY: &str = "/EFI/com.cachyos/";

    #[test]
    fn legacy_cachyos_entry_is_swept() {
        // Le cas réel du 2026-10-26 : nommage de l'ancien cachy-kernel-manager.
        let content = "title CachyOS 7.3.0-4-cachyos (Solus)\n\
                       linux /EFI/com.cachyos/kernel-cachyos.7.3.0-4-cachyos\n\
                       initrd /EFI/com.cachyos/initrd-cachyos.7.3.0-4-cachyos\n\
                       options root=PARTUUID=x quiet splash\n";
        assert!(entry_belongs_to_kernel(content, "7.3.0-4-cachyos", CACHY));
    }

    #[test]
    fn current_entry_is_swept() {
        let content = "title CachyOS 7.3.0-4-cachyos (Solus)\n\
                       linux /EFI/com.cachyos/kernel-7.3.0-4-cachyos\n\
                       initrd /EFI/com.cachyos/initrd-7.3.0-4-cachyos\n";
        assert!(entry_belongs_to_kernel(content, "7.3.0-4-cachyos", CACHY));
    }

    #[test]
    fn eac_entry_survives_plain_removal() {
        // Supprimer le CachyOS simple ne doit JAMAIS toucher l'entrée EAC :
        // le garde fournisseur (le `/` final de `/EFI/com.cachyos/`) rejette
        // `/EFI/com.cachyos.eac/`, et le jeton `-eac` rejette la version.
        let content = "title CachyOS EAC 7.3.7-2-cachyos-eac\n\
                       linux /EFI/com.cachyos.eac/kernel-7.3.7-2-cachyos-eac\n";
        assert!(!entry_belongs_to_kernel(content, "7.3.7-2-cachyos", CACHY));
    }

    #[test]
    fn eac_removal_only_touches_its_own_dir() {
        let eac = "/EFI/com.cachyos.eac/";
        let eac_entry = "linux /EFI/com.cachyos.eac/kernel-7.3.7-2-cachyos-eac\n";
        assert!(entry_belongs_to_kernel(eac_entry, "7.3.7-2-cachyos-eac", eac));
        // Le balayage EAC ne doit pas attraper l'entrée simple.
        let plain_entry = "linux /EFI/com.cachyos/kernel-7.3.7-2-cachyos\n";
        assert!(!entry_belongs_to_kernel(plain_entry, "7.3.7-2-cachyos-eac", eac));
    }

    #[test]
    fn solus_and_snapshot_entries_are_never_swept() {
        // Entrée Solus dont la chaîne de version chevauche un kver externe.
        let solus = "title Solus 7.3.8-378\n\
                     linux /EFI/com.solus-project/linux-vmlinuz-7.3.8-378\n\
                     initrd /EFI/com.solus-project/initramfs-7.3.8-378.img\n";
        assert!(!entry_belongs_to_kernel(solus, "7.3.8-378", CACHY));
        // Entrée snapshot btrfsmgr : ne pointe vers aucun ESP fournisseur.
        let snap = "title Snap daily 2026-12-12\n\
                    linux /btrfsmgr-snapshots-daily-2026-12-12/vmlinuz\n";
        assert!(!entry_belongs_to_kernel(snap, "7.3.0-4-cachyos", CACHY));
    }

    #[test]
    fn other_version_entry_survives() {
        let content = "linux /EFI/com.cachyos/kernel-7.3.1-1-cachyos\n";
        assert!(!entry_belongs_to_kernel(content, "7.3.0-4-cachyos", CACHY));
    }
}
