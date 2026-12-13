# Solus External Kernel Manager

> **⚠ Projet expérimental** — développé de façon « vibe-coded ». Non officiel,
> non affilié aux projets **Solus**, **CachyOS**, **Zen kernel** ni
> **Liquorix**.

---

## 🇫🇷 Français

**Solus External Kernel Manager** est un petit gestionnaire graphique (Qt6,
écrit en Rust) qui installe et gère des **noyaux Linux externes** sur une
distribution **Solus**. Quatre fournisseurs sont pris en charge, un par onglet
:

| Onglet | Fournisseur | Dépôt source |
|---|---|---|
| **CachyOS** | Noyaux CachyOS | `mirror.cachyos.org` (génération `x86_64_v4`, repli sur l'ancienne) |
| **CachyOS EAC** | noyau `linux-cachyos-eac` (Easy Anti-Cheat) | `mirror.cachyos.org` (génération `x86_64/cachyos`) |
| **Zen** | noyau `linux-zen` | dépôt `extra` d'Arch Linux |
| **Liquorix** | noyau `linux-lqx` | `liquorix.net` |

Un **cinquième onglet « Avancé »** compile un noyau depuis les sources de
kernel.org (voir plus bas : signature PGP, `.config`, `make`, installation par
le même chemin que les autres).

L'interface présente **quatre onglets en haut** (un par fournisseur), chacun
portant ses propres boutons **Actualiser / Installer / Supprimer** ; la zone
commune en bas rassemble la liste des noyaux installés, le noyau de
démarrage (systemd-boot), une **jauge de l'espace occupé sur la partition de
démarrage (ESP)** — la barre se remplit avec l'espace utilisé, avec le détail
« utilisé / total (libre) », mesuré même quand la partition n'est pas montée
(bouton « Mesurer », montage lecture seule temporaire) — et le journal
d'activité.

![Capture d'écran de Solus External Kernel Manager](screenshot.png)

### Ce que fait l'application

1. **Lecture du dépôt** : télécharge la base du dépôt (`.db`, formats zstd /
   gzip / xz supportés) et liste les noyaux disponibles avec leur **SHA256**
   et leur taille.
2. **Téléchargement vérifié** : récupère le paquet `.pkg.tar.zst` puis
   **vérifie le SHA256** avant toute installation.
3. **Découverte dynamique de la structure** : au lieu de supposer où se
   trouvent les fichiers dans le paquet, l'application **découvre** le dossier
   `usr/lib/modules/<…>` et le `vmlinuz` réels depuis l'archive. C'est le nom
   du dossier modules qui fait foi de l'identité du noyau (`uname -r`).
4. **Installation** (nécessite le mot de passe root) :
   - extraction des modules dans `/lib/modules/<nom>`, `depmod -a` ;
   - copie du `vmlinuz` sur l'ESP ( `/boot/EFI/<vendor>/kernel-<nom>` ) ;
   - génération de l'**initrd** avec `dracut` ;
   - création de l'**entrée de boot** systemd-boot / clr-boot-manager ;
   - le **noyau en cours d'utilisation est protégé** contre la suppression.
5. **Démarrage** : changement du noyau par défaut via
   `bootctl set-default` / l'entrée systemd-boot correspondante.

### Installation du paquet

Prérequis sur la machine cible : **Qt6 Base** (fourni par le système Solus),
**dracut**, **systemd-boot** (ou `clr-boot-manager`) et un **ESP monté en
`/boot`**.

```bash
# Installer depuis le dépôt eopkg « linuxon » (recommandé)
sudo eopkg install -y solus-external-kernel-manager

# … ou directement depuis le dépôt GitHub
sudo eopkg install -y https://github.com/Julien684/solus-external-kernel-manager/releases/download/v0.2.0-27/solus-external-kernel-manager-0.2.0-27-1-x86_64.eopkg
```

Le paquet est publié dans le dépôt eopkg personnel `linuxon`
(GitHub `Julien684/eopkg-repo` ; déjà configuré sur vos machines).

Puis lancer « Solus External Kernel Manager » depuis le menu d'applications.

### Utilisation de l'interface

1. Choisir l'onglet du fournisseur souhaité (CachyOS / CachyOS EAC / Zen /
   Liquorix).
2. Cliquer **Rafraîchir** pour interroger le dépôt et lister les noyaux.
3. Cliquer **Installer** sur la version voulue : le SHA256 est vérifié,
   l'application demande le **mot de passe root** et exécute l'installation.
4. Le noyau apparaît alors dans la liste « Noyaux installés » (zone commune).
5. Pour démarrer dessus : sélectionner le noyau et cliquer
   **Démarre** (modifie l'entrée systemd-boot par défaut), puis redémarrer.
6. La **suppression** d'un noyau externe retire modules, fichiers ESP et
   entrée de boot. Le noyau en cours (`uname -r`) ne peut pas être supprimé.

### Onglet « Avancé » : compiler un noyau depuis kernel.org

Le cinquième onglet ne vient pas d'un dépôt : il télécharge l'archive
officielle `linux-<version>.tar.xz` de **kernel.org**, la vérifie, la compile
localement, puis l'installe par le **même chemin** que les noyaux pacman
(modules, `depmod`, `dracut`, entrée systemd-boot).

1. **Lister les versions** — interroge `www.kernel.org/releases.json`
   (mainline / stable / longterm). Les versions en fin de vie sont marquées
   `EOL` et placées en fin de liste.
2. **1. Préparer** — télécharge l'archive (~150 Mo) **et sa signature PGP
   détachée**, vérifie la signature, extrait les sources et génère le
   `.config`. **Aucun privilège root** n'est nécessaire à cette étape.
3. **2. Ouvrir menuconfig** (optionnel) — lance `make menuconfig` dans un
   terminal. Si vous y touchez, votre configuration fait foi : les options de
   l'onglet ne sont **pas** réappliquées par-dessus.
4. **3. Compiler et installer** — `make -jN bzImage modules` en utilisateur
   normal, journal en direct, puis `sudo make modules_install`, `depmod`,
   `dracut` et l'entrée de boot.

| Option | Effet |
|---|---|
| Base du `.config` | `defconfig + localmodconfig` (matériel détecté → compilation plus courte), config du noyau courant, ou `defconfig` complet |
| Préemption | recopie le modèle de départ (défaut), ou force Aucune / Volontaire / Basse latence / Lazy |
| `-march=native` | ajoute `KCFLAGS=-march=native` (gain ~1 à 3 %, binaire non portable) |
| Suffixe | `LOCALVERSION`, termine `uname -r` (défaut `-kernelorg`) |
| Parallélisme | nombre de tâches `make -j` |

Trois garde-fous valent d'être connus :

- **Signature PGP obligatoire** : chaque archive est vérifiée. La clé
  signataire est importée depuis `keys.openpgp.org` si elle manque du
  trousseau, puis son empreinte est mémorisée
  (`~/.local/state/…/signing-keys.json`, modèle TOFU) et affichée dans le
  journal. Une archive non signée, mal signée ou dont la signature est vide ou
  tronquée est **refusée** : rien n'est compilé.
- **Suffixe de version non vide** : un noyau vanilla de la même version que
  celui de Solus écraserait ses modules dans `/lib/modules`. L'application
  refuse un `LOCALVERSION` vide et refuse une version **déjà installée**,
  avant de compiler — pas après trois heures.
- **Pas de fausse barre de progression** : `make` ne fournit pas de
  pourcentage. L'onglet affiche l'étape courante, le nombre d'objets compilés
  et le temps écoulé. La compilation est **annulable**, mais reprend de zéro.

`localmodconfig` ne garde que le matériel détecté au moment de la
configuration : un GPU, une carte réseau USB ou un contrôleur branché plus
tard ne sera pas reconnu — pour une machine évolutive, choisir
« defconfig complet ». LTO n'est pas exposé (Clang/LLVM requis).

Compilation longue : 30 min à plusieurs heures selon la machine, et ~12 Go
d'espace disque (sources + objets) dans
`~/.cache/solus-external-kernel-manager/kernel-build`.

Le noyau obtenu apparaît dans « Noyaux externes installés » avec le libellé
`kernel.org` et se supprime comme les autres (jamais le noyau en cours).

### Mode ligne de commande (sans GUI)

Handy pour les tests ou l'automatisation :

```bash
# Tester la lecture des quatre dépôts
solus-external-kernel-manager --fetch-test

# … et en plus télécharger un paquet et vérifier son SHA256
solus-external-kernel-manager --fetch-test --download

# Installer un noyau sans GUI (mot de passe root via variable)
SEKM_SUDO_PASS=*** solus-external-kernel-manager --install liquorix
#    <kind> ∈ { cachyos | cachyos-eac | zen | liquorix }

# Lister les noyaux externes installés
solus-external-kernel-manager --list

# Espace libre de la partition de démarrage (ESP), même non montée
SEKM_SUDO_PASS=*** solus-external-kernel-manager --boot-space

# Secure Boot : état, politique de signature, signature des noyaux installés
solus-external-kernel-manager --sign-status
solus-external-kernel-manager --sign-policy auto     # auto | always | never
SEKM_SUDO_PASS=*** solus-external-kernel-manager --sign all

# Noyau kernel.org : liste, préparation (archive + PGP + config), compilation
solus-external-kernel-manager --kernelorg-list
solus-external-kernel-manager --kernelorg-stage 6.12.118 --base localmod
SEKM_SUDO_PASS=*** solus-external-kernel-manager --kernelorg-build 6.12.118 --jobs 3
#    options : --base current|localmod|defconfig   --preempt keep|none|voluntary|full|lazy
#              --no-march   --jobs N   --localversion X   --build-root DIR
```

### Notes techniques / sécurité

- **Secure Boot** : avec Secure Boot actif, le firmware refuse un `vmlinuz`
  dont la signature n'est pas dans sa base `db`. Le gestionnaire peut signer
  les noyaux qu'il installe (`sbsigntools` requis) :
  1. créer une clé une fois pour toutes dans
     `~/.config/solus-external-kernel-manager/secureboot/` :
     `openssl req -new -x509 -newkey rsa:2048 -nodes -days 3650 \
      -keyout signing.key -out signing.crt -subj "/CN=SEKM Secure Boot/"` ;
  2. **enrôler `signing.crt` dans le firmware** (mode Setup, ou `mokutil`
     si un shim est installé) et signer aussi **systemd-boot** — sans cela,
     la signature du noyau ne suffit pas ;
  3. dans l'onglet `systemd-boot`, le groupe « Secure Boot » propose deux
     boutons : **Installer sbsigntools…** (eopkg, mot de passe root demandé)
     et **Créer la clé de signature…** (openssl, sans root). La case
     « Signer les noyaux à l'installation » est active par défaut dès que
     Secure Boot est détecté ; `sekm --sign all` signe les noyaux déjà
     installés.
  Seul le `vmlinuz` est signable (un initrd n'est pas un binaire PE et n'est
  pas vérifié par le firmware). Les noyaux CachyOS arrivent **déjà signés**
  par CachyOS : si le certificat « CachyOS CA » est enrôlé, aucune signature
  supplémentaire n'est nécessaire.
- L'application ne modifie jamais les noyaux natifs Solus ; elle n'installe
  que des noyaux « externes » dans leur arborescence dédiée.
- Journal des opérations : `~/.local/state/solus-external-kernel-manager/manager.log`.

### Tests

```bash
# Tests unitaires (parsers, .config noyau, chemins, TOFU, sécurité)
cargo test --release

# Tests de non-régression : unitaires + démarrage de CHAQUE onglet sans
# affichage + CLI kernel.org + absence de fuite de signaux
tests/nonregression.sh
```

Le script de non-régression vérifie notamment ce qu'une compilation ne peut pas
attraper : un onglet dont le layout a été libéré, une page vide, une fuite de
`QObject::disconnect`. La compilation réelle d'un noyau n'y figure pas (trop
longue) ; elle se teste à la main avec
`--kernelorg-stage <version>` puis `--kernelorg-build`.

### Construction depuis les sources

```bash
# Prérequis : Rust (≥ 1.85) + les libs de développement Qt6 (qmake6, Qt6 Widgets)
cargo build --release
# Binaire : target/release/solus-external-kernel-manager

# Générer le paquet .eopkg
python3 build_eopkg.py . .
```

---

## 🇬🇧 English

**Solus External Kernel Manager** is a small graphical manager (Qt6, written
in Rust) that installs and manages **external Linux kernels** on a **Solus**
distribution. Four providers are supported, one per tab:

| Tab | Provider | Source repository |
|---|---|---|
| **CachyOS** | CachyOS kernels | `mirror.cachyos.org` (`x86_64_v4` generation, fallback to the previous one) |
| **CachyOS EAC** | `linux-cachyos-eac` kernel (Easy Anti-Cheat) | `mirror.cachyos.org` (`x86_64/cachyos` generation) |
| **Zen** | `linux-zen` kernel | Arch Linux `extra` repository |
| **Liquorix** | `linux-lqx` kernel | `liquorix.net` |

The UI shows **four tabs on top** (one per provider), each with its own
**Refresh / Install / Remove** buttons; the shared area below holds the
installed-kernels list, the boot kernel (systemd-boot), a **usage gauge for the
boot partition (ESP)** — the bar fills with used space, showing
"used / total (free)", measured even when the partition is not mounted
(« Mesurer » button, temporary read-only mount) — and an activity log.

![Solus External Kernel Manager screenshot](screenshot.png)

### What the application does

1. **Reads the repository**: downloads the repository database (`.db`,
   zstd / gzip / xz formats supported) and lists the available kernels with
   their **SHA256** and size.
2. **Verified download**: fetches the `.pkg.tar.zst` package and **checks the
   SHA256** before any installation.
3. **Dynamic layout discovery**: instead of assuming where files live inside
   the package, the application **discovers** the real `usr/lib/modules/<…>`
   directory and `vmlinuz` from the archive. The modules-directory name is the
   kernel's canonical identity (`uname -r`).
4. **Install** (requires the root password):
   - extracts the modules into `/lib/modules/<name>`, runs `depmod -a`;
   - copies the `vmlinuz` to the ESP (`/boot/EFI/<vendor>/kernel-<name>`);
   - generates the **initrd** with `dracut`;
   - creates the **boot entry** for systemd-boot / clr-boot-manager;
   - the **currently running kernel is protected** against removal.
5. **Boot**: changes the default kernel via `bootctl set-default` / the
   matching systemd-boot entry.

### Installing the package

Prerequisites on the target machine: **Qt6 Base** (provided by Solus),
**dracut**, **systemd-boot** (or `clr-boot-manager`) and an **ESP mounted at
`/boot`**.

```bash
# Install from the personal eopkg repo "linuxon" (recommended)
sudo eopkg install -y solus-external-kernel-manager

# … or directly from the GitHub repository
sudo eopkg install -y https://github.com/Julien684/solus-external-kernel-manager/releases/download/v0.2.0-27/solus-external-kernel-manager-0.2.0-27-1-x86_64.eopkg
```

The package is published in the personal `linuxon` eopkg repository
(GitHub `Julien684/eopkg-repo`; already configured on your machines).

Then launch "Solus External Kernel Manager" from the application menu.

### Using the interface

1. Pick the provider tab you want (CachyOS / CachyOS EAC / Zen / Liquorix).
2. Click **Refresh** to query the repository and list the kernels.
3. Click **Install** on the desired version: the SHA256 is verified, the
   application asks for the **root password** and runs the install.
4. The kernel then shows up in the "Installed kernels" list (shared area).
5. To boot it: select the kernel and click **Boot** (changes the systemd-boot
   default entry), then reboot.
6. **Removing** an external kernel deletes its modules, ESP files and boot
   entry. The running kernel (`uname -r`) cannot be removed.

### "Advanced" tab: building a kernel from kernel.org

The fifth tab does not come from a repository: it downloads the official
`linux-<version>.tar.xz` archive from **kernel.org**, verifies it, compiles it
locally, then installs it through the **same path** as the pacman kernels
(modules, `depmod`, `dracut`, systemd-boot entry).

1. **List versions** — queries `www.kernel.org/releases.json`
   (mainline / stable / longterm). End-of-life versions are flagged `EOL`
   and pushed to the end of the list.
2. **1. Prepare** — downloads the archive (~150 MB) **and its detached PGP
   signature**, verifies the signature, extracts the sources and generates the
   `.config`. **No root privileges** are needed at this stage.
3. **2. Open menuconfig** (optional) — runs `make menuconfig` in a terminal.
   If you edit anything there, your configuration wins: the tab's options are
   **not** re-applied on top.
4. **3. Build and install** — `make -jN bzImage modules` as a normal user with
   a live log, then `sudo make modules_install`, `depmod`, `dracut` and the
   boot entry.

| Option | Effect |
|---|---|
| `.config` base | `defconfig + localmodconfig` (detected hardware → shorter build), running kernel config, or full `defconfig` |
| Preemption | copy the starting model (default), or force None / Voluntary / Low-latency / Lazy |
| `-march=native` | adds `KCFLAGS=-march=native` (~1-3 % gain, non-portable binary) |
| Suffix | `LOCALVERSION`, appended to `uname -r` (default `-kernelorg`) |
| Jobs | number of `make -j` tasks |

Three safeguards are worth knowing:

- **PGP signature required**: every archive is verified. The signing key is
  imported from `keys.openpgp.org` when missing, then its fingerprint is
  remembered (`~/.local/state/…/signing-keys.json`, TOFU model) and shown in
  the log. An unsigned, badly signed, empty or truncated signature is
  **rejected**: nothing gets compiled.
- **Non-empty version suffix**: a vanilla kernel of the same version as the
  Solus one would overwrite its modules in `/lib/modules`. An empty
  `LOCALVERSION` is refused, and so is an **already installed** version —
  before compiling, not three hours in.
- **No fake progress bar**: `make` reports no percentage. The tab shows the
  current stage, the number of compiled objects and elapsed time. The build is
  **cancellable**, but restarts from scratch.

`localmodconfig` only keeps hardware detected at configuration time: a GPU, a
USB network adapter or a controller plugged in later will not be recognised —
pick "full defconfig" for a machine that will evolve. LTO is not exposed
(Clang/LLVM required).

Long build: 30 minutes to several hours depending on the machine, and ~12 GB of
free space (sources + objects) in
`~/.cache/solus-external-kernel-manager/kernel-build`.

The resulting kernel shows up in "Installed external kernels" labelled
`kernel.org` and is removed like the others (never the running kernel).

### Command-line mode (no GUI)

Handy for testing or automation:

```bash
# Test reading the four repositories
solus-external-kernel-manager --fetch-test

# … plus download a package and verify its SHA256
solus-external-kernel-manager --fetch-test --download

# Install a kernel without the GUI (root password via environment)
SEKM_SUDO_PASS=*** solus-external-kernel-manager --install liquorix
#    <kind> ∈ { cachyos | cachyos-eac | zen | liquorix }

# List installed external kernels
solus-external-kernel-manager --list

# Free space of the boot partition (ESP), even when unmounted
SEKM_SUDO_PASS=*** solus-external-kernel-manager --boot-space

# Secure Boot: status, signing policy, sign installed kernels
solus-external-kernel-manager --sign-status
solus-external-kernel-manager --sign-policy auto     # auto | always | never
SEKM_SUDO_PASS=*** solus-external-kernel-manager --sign all

# kernel.org kernel: list, prepare (archive + PGP + config), build
solus-external-kernel-manager --kernelorg-list
solus-external-kernel-manager --kernelorg-stage 6.12.118 --base localmod
SEKM_SUDO_PASS=*** solus-external-kernel-manager --kernelorg-build 6.12.118 --jobs 3
#    options: --base current|localmod|defconfig   --preempt keep|none|voluntary|full|lazy
#             --no-march   --jobs N   --localversion X   --build-root DIR
```

### Technical / security notes

- **Secure Boot**: with Secure Boot enabled the firmware rejects a `vmlinuz`
  whose signature is not in its `db`. The manager can sign the kernels it
  installs (requires `sbsigntools`):
  1. create a key once in `~/.config/solus-external-kernel-manager/secureboot/`
     with `openssl req -new -x509 -newkey rsa:2048 -nodes -days 3650 \
     -keyout signing.key -out signing.crt -subj "/CN=SEKM Secure Boot/"`;
  2. **enroll `signing.crt` in the firmware** (Setup Mode, or `mokutil` when a
     shim is installed) and sign **systemd-boot** too — the kernel signature
     alone is not enough;
  3. in the systemd-boot tab, the "Secure Boot" group offers two buttons:
     **Install sbsigntools…** (eopkg, asks for the root password) and
     **Create signing key…** (openssl, no root). "Sign kernels on install" is
     on by default as soon as Secure Boot is detected; `sekm --sign all` signs
     already installed kernels.
  Only the `vmlinuz` is signable (an initrd is not a PE binary and is not
  verified by the firmware). CachyOS kernels arrive **already signed** by
  CachyOS: if the "CachyOS CA" certificate is enrolled, no extra signature is
  needed.
- The application never touches native Solus kernels; it only installs
  "external" kernels into their dedicated tree.
- Operation log: `~/.local/state/solus-external-kernel-manager/manager.log`.

### Building from source

```bash
# Prerequisites: Rust (≥ 1.85) + Qt6 development libraries (qmake6, Qt6 Widgets)
cargo build --release
# Binary: target/release/solus-external-kernel-manager

# Unit tests
cargo test --release

# Generate the .eopkg package
python3 build_eopkg.py . .
```
