# Dokumentasi OpenROS-Rust

Panduan instalasi, konfigurasi, upgrade, dan paket ekstra untuk **OpenROS-Rust** (versi online interaktif tersedia di https://dionipe.github.io/OpenROS-Rust/docs.html).

---

## 1. Pengenalan & Port Default

**OpenROS-Rust** adalah sistem operasi router open-source yang ditulis dengan Rust di atas kernel **Linux 7.3 LTS**. Seluruh layanan manajemen dikemas dalam biner statis multi-call `openrosd` dengan konfigurasi persisten pada partisi `/rw`.

| Layanan | Port | Keterangan |
|---|---|---|
| **SSH & SFTP/SCP** | `22/tcp` | Console CLI interaktif + transfer file via SCP/SFTP |
| **WebFig & REST API (HTTP)** | `80/tcp` | Antarmuka web (`/webfig/`) dan endpoint `/rest/*` |
| **WebFig & REST API (HTTPS)** | `443/tcp` | TLS self-signed otomatis + SSTP duplex tunnel |
| **WinBox 4** | `8291/tcp` | Protokol EC-SRP5 + M2 TLV kompatibel WinBox 4 |
| **RouterOS Binary API** | `8728/tcp`, `8729/tcp` | Sentence API plaintext & TLS |
| **SNMP Agent** | `161/udp` | SNMPv1/v2c (`IF-MIB`, `ifXTable`, `HOST-RESOURCES-MIB`, `MIKROTIK-MIB`) |
| **CAPsMAN (CAPWAP)** | `5246/udp`, `5247/udp` | Control & Data listener saat `CAPsMAN → Manager` aktif |
| **Accel-PPP CoA/DM** | `3799/udp` | RADIUS Disconnect-Message / Change-of-Authorization untuk BRAS PPPoE |

> **Gunakan HTTPS.** Pada router baru atau sesudah reset, HTTP polos (port 80) dan API polos ditolak dari jaringan. Buka `https://<IP-Router>`: sertifikatnya dibuat sendiri oleh router (self-signed), sehingga browser memberi peringatan pada kunjungan pertama; pastikan alamatnya benar router Anda sebelum menyetujuinya. Bila HTTP memang diperlukan, buka hanya untuk subnet tepercaya, mis. `/ip service set www address=192.168.88.0/24` (sandi lalu terkirim tanpa enkripsi). Router yang di-upgrade berperilaku seperti sebelumnya.

- **Login default**: username `admin`, password kosong. Ubah segera dengan:
  ```text
  /user set admin password="password-baru"
  ```

---

## 2. Instalasi ke Disk (BIOS & UEFI)

1. Unduh ISO terbaru dari https://github.com/dionipe/OpenROS-Rust/releases/latest dan boot VM/mesin fisik (mendukung Legacy BIOS & UEFI).
2. Cek perangkat disk dan jalankan installer:
   ```text
   /disk print
   /system install disk=/dev/vda
   ```
   *(Gunakan `/dev/sda` untuk SATA/SCSI atau `/dev/nvme0n1` untuk NVMe).*
3. Installer membuat partisi boot FAT32 (`OPENROSBOOT`) dan partisi data persisten ext4 (`OPENROSRW` → `/rw`).
4. Jalankan `/system shutdown`, lepas CD-ROM ISO, lalu boot ulang dari disk.

### Instalasi Cloud Image (`.qcow2` + Cloud-Init — Proxmox VE / IDVE / KVM)

OpenROS-Rust menyediakan image cloud siap pakai (`openros-rust-0.8.5-x86_64.qcow2`, Hybrid BIOS + UEFI, dilengkapi **QEMU Guest Agent** dan auto-resize partisi `/rw`):

1. Unduh `openros-rust-0.8.5-x86_64.qcow2` dari halaman [GitHub Releases](https://github.com/dionipe/OpenROS-Rust/releases/latest) dan impor sebagai disk VM di **Proxmox VE**, **IDVE**, **KVM/QEMU**, atau **OpenStack**.
2. Pasang drive **Cloud-Init (`cidata` / `config-2`)** dan atur hostname, user, password, SSH public key, serta konfigurasi IP statis / DHCP (mendukung Cloud-Init v1 maupun Netplan v2). Jika tidak ada konfigurasi IP, DHCP Client otomatis aktif di `ether1`.
   Hanya akun utama `user:` dan user yang meminta lewat `sudo:` atau `groups:` (`sudo`, `wheel`, `admin`) yang masuk grup `full`; user lain `read`, dan SSH key hanya berlaku untuk akun tempat ia ditulis. Bila hanya ada satu akun, akun itu tetap `full`. Sesudah upgrade dari rilis lama, baris key dipindahkan ke pemiliknya pada boot pertama selama drive masih terpasang; tanpa drive, periksa `/user ssh-keys print`. Grup akun lama tidak diubah.
3. Boot VM — akses SSH (menggunakan password maupun SSH key) dan WebFig langsung aktif sesuai parameter Cloud-Init.
4. **Catatan Login WinBox 4 pada Cloud-Init (`$6$` hash)**:
   Hypervisor seperti Proxmox VE dan IDVE secara default mengirim password Cloud-Init dalam bentuk hash satu arah SHA-512 (`$6$...`). Karena protokol **WinBox 4 (EC-SRP5)** tidak dapat memverifikasi password dari hash satu arah, lakukan salah satu langkah berikut sekali saja setelah boot pertama untuk membuka WinBox 4 secara permanen:
   - Jalankan di CLI/SSH:
     ```text
     /user set <username> password=<password-anda>
     ```
     *(mendukung baik `/user set dionipe password=...` maupun `/user set name=dionipe password=...`)*, **atau**
   - Login 1× lewat **WebFig** (`https://<IP-Router>`, setujui peringatan sertifikat; lihat catatan HTTPS di bawah) menggunakan username & password Cloud-Init Anda.
   - *(Opsional untuk template Cloud-Init kustom)*: jika template mengirimkan `plain_text_passwd`, WinBox 4 langsung dapat digunakan sejak boot pertama tanpa langkah tambahan.

### AWS EC2 Nitro (`.qcow2` → AMI)

Image v0.9.0 belum membawa driver jaringan AWS ENA, jadi instance Nitro tidak
mendapat interface jaringan. Gunakan rilis yang memuat commit `8e9c08e`
(v0.9.1 atau lebih baru): `CONFIG_ENA_ETHERNET=y`, `CONFIG_NVME_CORE=y`, dan
`CONFIG_BLK_DEV_NVME=y` semuanya built-in di kernel, sehingga tidak perlu
modul tambahan di initramfs untuk NIC ENA maupun volume root EBS NVMe.

Image `.qcow2` saat ini memakai tabel partisi MBR (`dos`) dengan GRUB BIOS
dan `EFI/BOOT/BOOTX64.EFI` di partisi boot FAT32. Untuk import ke EC2:

1. Import `.qcow2` sebagai snapshot EBS dengan AWS VM Import/Export, lalu
   register AMI dari snapshot tersebut sebagai root device HVM x86_64.
2. Saat `aws ec2 register-image`, gunakan `--boot-mode legacy-bios` dan
   `--ena-support`. Mode `uefi` murni belum didukung layout MBR saat ini;
   `uefi-preferred` hanya dipakai bila instance type tujuan benar-benar
   menyediakan fallback Legacy BIOS.
3. Launch instance Nitro (mis. keluarga `t3`) dengan security group yang
   membatasi port manajemen (SSH/WebFig/WinBox/API) hanya dari alamat admin.
4. Bila OpenROS dipakai sebagai router/VPN gateway untuk trafik yang
   diteruskan, nonaktifkan **source/destination check** pada ENI dan atur
   route table VPC mengarah ke ENI tersebut.
5. Boot log tersedia di EC2 Serial Console/System Log karena GRUB memakai
   `console=ttyS0,115200`. Bila boot berhenti sebelum jaringan naik, lampirkan
   log serial tersebut ke issue agar tahap GRUB/initramfs/kernel dapat
   dibedakan.

### Armbian (`arm64`) Native `.deb` (SBC & STB)

Untuk board SBC/STB berbasis **Armbian `arm64`** (Orange Pi, NanoPi R2S/R4S/R5S,
Raspberry Pi 4/5, maupun STB Amlogic/Rockchip), tersedia paket universal
`openros-rust_<versi>_arm64.deb` (binary static musl `aarch64` + unit `systemd`)
yang berjalan langsung di atas Armbian tanpa mengganggu OpenSSH bawaan host:

```bash
wget https://github.com/dionipe/OpenROS-Rust/releases/download/v0.9.1-rc.2/openros-rust_0.9.1~rc2_arm64.deb
sudo apt update && sudo apt install -y ./openros-rust_0.9.1~rc2_arm64.deb
sudo systemctl status openrosd
sudo openros
```

Setelah aktif, kelola router melalui **WinBox 4** (`:8291`), **WebFig** (`https://<IP-Armbian>`), atau CLI `sudo openros`. Script build tersedia di `image/build-armbian-deb.sh`.

---

## 3. Konfigurasi Jaringan Dasar

```text
# Identitas, IP, dan default gateway
/system identity set name="Router-Core"
/ip address add address=192.168.200.5/24 interface=ether1 comment="WAN"
/ip address add address=192.168.88.1/24 interface=ether2 comment="LAN"
/ip route add dst-address=0.0.0.0/0 gateway=192.168.200.254

# Bridge & VLAN
/interface bridge add name=bridge-lan vlan-filtering=yes
/interface bridge port add bridge=bridge-lan interface=ether2 pvid=10
/interface vlan add name=vlan10 vlan-id=10 interface=bridge-lan
/ip address add address=10.10.10.1/24 interface=vlan10
```

### Dukungan Hardware NIC SFP / 10G–100G & Anti-Stuck Boot (v0.4.10)
Mulai **v0.4.10**, kernel Linux 7.3 LTS mengaktifkan `CONFIG_MODULES=y`: driver inti (`virtio_net`, `vmxnet3`, `e1000`, `e1000e`, `igb`, `igc`, `ixgbe`, `r8169`, `tg3`, `sky2`, USB Ethernet) tetap **built-in**, sedangkan driver Enterprise SFP/QSFP dikompilasi sebagai **modul `.ko`** yang dimuat secara asinkron dengan batas waktu (`timeout 12s`) sehingga perangkat PCI bermasalah tidak pernah membuat boot macet:
- **Chelsio (`0x1425`)**: modul `cxgb`, `cxgb3`, `cxgb4`, `cxgb4vf` + firmware `t3fw`/`t4fw`/`t5fw`/`t6fw`
- **Intel**: built-in `e1000`, `e1000e`, `igb`, `igc` (2.5G), `ixgbe` (10G SFP+); modul `i40e` (X710/XL710), `iavf`, `ice` (E810 25G/100G)
- **Mellanox / NVIDIA**: modul ConnectX-3/4/5/6/7 (`mlx4_core`, `mlx4_en`, `mlx5_core`)
- **Broadcom, Solarflare, QLogic, Emulex, Aquantia, Myricom**: modul `bnx2`, `bnx2x`, `bnxt_en`, `sfc`, `sfc-falcon`, `qede`, `qlcnic`, `be2net`, `atlantic`, `myri10ge`, plus `CONFIG_SFP` & `CONFIG_PHYLINK`.
- **Blacklist & Safe Mode**: Tambahkan `blacklist <nama_modul>` di `/rw/etc/openros/modprobe-blacklist.conf`, periksa log probe di `/run/openros-pci-probe.log`, atau pilih **Safe Mode (`nomodprobe=1`)** pada menu boot GRUB/ISOLINUX.

### Tunnel, MACVLAN & MACsec (WinBox 4 & CLI)
Mendukung penuh pembuatan & pengelolaan **GRE Tunnel**, **IP Tunnel (IPIP)**, **EoIP**, **VXLAN**, **MACVLAN**, serta **MACsec** (+ **MKA Profiles**) langsung dari WinBox 4, WebFig, maupun CLI.

### Neighbor Discovery Settings (CDP / LLDP / MNDP)
Kelola protokol penemuan perangkat tetangga lewat **WinBox 4 → IP → Neighbors → Discovery Settings** atau CLI, lengkap dengan built-in interface list `all` dan `none`:
```text
/ip neighbor discovery-settings set discover-interface-list=all discover-interval=1m protocol=cdp,lldp,mndp mode=tx-and-rx
/ip neighbor print
```

---

## 4. DHCP Server, DHCP Relay, Hotspot & DNS

```text
# DHCP Client (WAN — otomatis mempertahankan IP statis pada interface yang sama)
/ip dhcp-client add interface=ether1 add-default-route=yes use-peer-dns=yes

# DHCP Server (LAN) — atau gunakan WinBox: IP -> DHCP Server -> DHCP Setup
/ip pool add name=lan-pool ranges=192.168.88.10-192.168.88.250
/ip dhcp-server network add address=192.168.88.0/24 gateway=192.168.88.1 dns-server=192.168.88.1,1.1.1.1
/ip dhcp-server add name=dhcp-lan interface=ether2 address-pool=lan-pool lease-time=10m

# DHCP Relay (RFC 2131 / RFC 3046 Option 82)
/ip dhcp-relay add name=relay1 interface=ether2 dhcp-server=10.10.0.2 local-address=192.168.50.1 add-relay-info=yes relay-info-remote-id=router-core-1

# DNS Resolver, Static Entry & Live Cache
# /etc/resolv.conf otomatis mengarah ke resolver lokal (127.0.0.1) terlebih dahulu dengan fallback upstream,
# sehingga setiap lookup router langsung tercatat live di IP -> DNS -> Cache (WinBox 4 & WebFig)
/ip dns set servers=1.1.1.1,8.8.8.8 allow-remote-requests=yes
/ip dns static add name=router.lan address=192.168.88.1
/ip dns cache print
/ip dns cache flush
```

### Hotspot (Captive Portal)
- **WinBox 4**: Gunakan **IP → Hotspot → Hotspot Setup** (wizard 9 langkah) serta seluruh 11 tab (`Servers`, `Server Profiles`, `Users`, `User Profiles`, `Active`, `Hosts`, `IP Bindings`, `Service Ports`, `Walled Garden`, `Walled Garden IP List`, `Cookies`).
- **WebFig**: Buka **IP → Hotspot → Hotspot Setup** untuk setup 1-klik. Halaman login tersedia di `/hotspot/login` dengan auto-redirect OS CNA (`/generate_204`, `/hotspot-detect.html`, `/connecttest.txt`, `/ncsi.txt`), enforcing `nftables` (`table inet openros_hotspot`), dan integrasi opsional ke **RADIUS User Manager**.

---

## 5. Firewall (nftables), Conntrack/CGNAT & Queues (QoS)

```text
# NAT Masquerade, CGNAT (netmap / same / masquerade to-ports) & Filter dasar
/ip firewall nat add chain=srcnat out-interface=ether1 action=masquerade
/ip firewall nat add chain=srcnat src-address=100.64.0.0/24 action=netmap to-addresses=203.0.113.0/24
/ip firewall filter add chain=input connection-state=established,related action=accept
/ip firewall filter add chain=forward action=fasttrack-connection connection-state=established,related

# Simple Queue & Queue Tree (Linux tc HTB)
/queue simple add name=client-10 target=192.168.88.10/32 max-limit=10M/20M
/queue type add name=cake-wan kind=cake
/queue tree add name=wan-down parent=global packet-mark=down-pkt queue=default-small max-limit=100M
```
- **RAM-aware Conntrack**: OpenROS-Rust otomatis menyetel `nf_conntrack_max` sesuai kapasitas RAM router dan dapat disesuaikan secara live lewat **IP → Firewall → Connections → Tracking** (WinBox 4 & WebFig).
- **Layer7 Protocols**: Mendukung CRUD penuh `/ip firewall layer7-protocol` di **WinBox 4** (`IP → Firewall → Layer7 Protocols`), **WebFig**, REST API, dan CLI:
  ```text
  /ip firewall layer7-protocol add name=youtube regexp="^.+(youtube.com|googlevideo.com).*$"
  /ip firewall layer7-protocol print
  ```

### 5.1 CGNAT — Deterministic Port Block Allocation (PBA, RFC 6431)

OpenROS-Rust menyediakan **CGNAT Deterministic PBA** di menu WebFig **IP → CGNAT (PBA)** (serta CLI `/ip firewall cgnat-pba` dan REST `/rest/ip/cgnat/*`), yang dikompilasi ke tabel `nftables` terpisah (`table ip openros_cgnat_pba`) dengan *hierarchical jump chain* (64 subscriber per sub-chain).

- **Mengapa pembagian IP publiknya bersifat statis/deterministik?**
  Memang *by design*: setiap IP private pelanggan dipetakan tetap ke satu pasangan `(IP Publik + rentang port)`, misalnya `100.64.0.1 → 203.0.113.1:1024-2031`, `100.64.0.2 → 203.0.113.1:2032-3039`, dst. Keuntungannya:
  1. **Zero-Logging & Compliance (`O(1)` Reverse Lookup):** Tidak perlu menyimpan log NAT jutaan sesi per detik; cukup cari `Public IP + Port` di tab **Capacity & Reverse Lookup** (atau ekspor **CSV**) untuk mengetahui IP private pelanggan.
  2. **Wire-Speed:** Lookup `O(log N)` di `nftables` tanpa mengganggu tabel firewall utama.
  3. **Stabil untuk Aplikasi:** IP publik pelanggan tidak berubah-ubah saat sesi aktif (ramah mobile banking, game online, VPN, VoIP).
  *(Bila butuh NAT dinamis/pool biasa tanpa deterministic PBA, gunakan `/ip firewall nat` standar dengan `src-nat`/`same`/`netmap`.)*

- **4 Tab di WebFig (`IP → CGNAT (PBA)`):**
  1. **PBA Profiles**: Tambah/edit profil (`name`, `private-pool`, `public-pool`, `out-interface`, `port-start`, `port-end`, `block-size` = `auto`/`512`/`1024`/`2048`/`4096`).
  2. **Capacity & Reverse Lookup**: Ringkasan kapasitas (total IP private/publik, blok per IP, port/pelanggan, overflow) serta form **Reverse Lookup** instan (`Public IP + Port → Private IP`).
  3. **Allocation Table**: Daftar pemetaan `Private IP → Public IP : Port Range` beserta filter & ekspor CSV (`/rest/ip/cgnat/export.csv`).
  4. **Generated nftables**: Pratinjau ruleset `table ip openros_cgnat_pba` yang diterapkan saat klik **Apply PBA to nftables** (`POST /rest/ip/cgnat/apply`).

- **Contoh CLI & Rumus Kapasitas:**
  ```text
  /ip pool add name=cgnat-priv ranges=100.64.0.1-100.64.0.254
  /ip pool add name=cgnat-pub ranges=203.0.113.1-203.0.113.4
  /ip firewall cgnat-pba add name=cgnat-isp1 private-pool=cgnat-priv public-pool=cgnat-pub out-interface=ether1 port-start=1024 port-end=65535 block-size=auto
  ```
  - **Rumus:** `Max Subscribers = Jumlah IP Publik × floor((port_end - port_start + 1) / block_size)`.
  - Rekomendasi umum ISP rumahan: `block-size=auto` atau `1024`–`2048` port/pelanggan.

---

## 6. Routing Hybrid (BIRD 3 untuk BGP & FRR untuk MPLS/OSPF)

Mulai **v0.4.1**, OpenROS-Rust menjalankan arsitektur **Hybrid Routing**:
- **BIRD 3.1.8 (multithreaded)**: menangani **BGP** (IPv4/IPv6, Route Reflector, Multihop, Passive, TCP MD5, BFD), **Routing Filters**, dan **RPKI ROA** (`/etc/bird/bird.conf` + `/rw/etc/bird-custom.conf`, divalidasi dengan `bird -p` sebelum `birdc configure`).
- **FRR (`mgmtd`, `zebra`, `ospfd`, `bfdd`, `ldpd`)**: menangani **MPLS LDP**, **OSPF**, dan **BFD** + sysctl kernel MPLS (`net.mpls.platform_labels`).

### 6.1 BGP (BIRD 3) di WebFig & Routing Filters
- **Tab Utama di WebFig (`Routing → BGP (BIRD 3)`):**
  1. **Sessions (Live)**: Memantau status sesi BGP (`Established`/uptime sinkron system clock/jumlah prefix) dengan nama chain filter asli (`isp-in`/`isp-out`).
  2. **Connections / Instances / Templates**: CRUD penuh BGP instance (`local-as`, `router-id`) dan peer (`remote-address`, `remote-as`, `input-filter`, `output-filter`, `use-bfd`, `multihop`, `passive`, `next-hop-self`, `password`).
  3. **BIRD 3 Routes & Config**: Menampilkan tabel route aktif (`DAb` untuk BGP dinamis, `DAbh` untuk RTBH blackhole) serta pratinjau `/etc/bird/bird.conf` + editor `/rw/etc/bird-custom.conf`.
- **Perilaku Routing Filter (`Routing → Filters`):**
  - **Modify-Only Fallthrough**: Rule tanpa `accept`/`reject` (mis. `if (dst in 10.0.0.0/8) { set bgp-local-pref 200; }`) mengubah atribut route lalu evaluasi lanjut ke rule berikutnya, sama seperti RouterOS.
  - **RTBH Blackhole**: `set blackhole yes` otomatis dirender menjadi `dest = RTD_BLACKHOLE;` di BIRD 3.
  - **Aksi Live**: Klik **Apply & Reload BIRD 3** (validasi `bird -p` + `birdc configure`) untuk menerapkan perubahan tanpa memutus sesi BGP yang sedang aktif.

### 6.2 MPLS / LDP (FRR) di WebFig & Kernel Linux
- **Tab Utama di WebFig (`Routing → MPLS / LDP (FRR)`):**
  1. **LDP Instance & Interfaces**: Konfigurasi `lsr-id`, `transport-addresses`, `loop-detect`, `mpls-mtu` (disarankan `>= 1508` untuk 1–2 label), dan `input=yes` (otomatis menyetel `net.mpls.conf.<if>.input=1` & `net.mpls.platform_labels=1048575`).
  2. **LDP Neighbors (Live) & Forwarding Table**: Memantau neighbor `OPERATIONAL` serta tabel label switching (PUSH/SWAP/POP PHP) langsung dari kernel MPLS FIB (`ip -M route show`).
  3. **Accept / Advertise Filters**: Membatasi distribusi label LDP (best practice ISP: hanya blok loopback `/32` router PE/P).
  4. **FRR Daemons & Config**: Pratinjau managed block `/etc/frr/frr.conf` + tombol **Apply & Reload FRR** (`vtysh -b`).

```text
# BGP (otomatis dirender ke BIRD 3)
/routing bgp instance add name=core-bgp as=65001 router-id=10.255.0.1
/routing filter rule add chain=isp-in prefix=0.0.0.0/0 action=accept local-pref=200
/routing bgp connection add name=peer-isp instance=core-bgp remote.address=192.168.200.254 remote.as=65000 input-filter=isp-in

# MPLS LDP (FRR ldpd + kernel MPLS)
/mpls ldp add lsr-id=10.255.0.1 transport-addresses=10.255.0.1
/mpls ldp interface add interface=ether1
/mpls interface add interface=ether1 mpls-mtu=1508 input=yes

# OSPF v2 (FRR ospfd)
/routing ospf instance add name=default-v2 version=2 router-id=10.255.0.1
/routing ospf area add name=backbone area-id=0.0.0.0 instance=default-v2
/routing ospf interface-template add area=backbone interfaces=ether2 networks=192.168.88.0/24
```

Seluruh menu ini juga dapat dikelola dari **WinBox 4** (`Routing → BGP`, `Routing → Filters`, `MPLS`) maupun **WebFig** (`Routing → Overview (BIRD 3 + FRR)`, `Routing → BGP (BIRD 3)`, `Routing → MPLS / LDP (FRR)`, `Routing → OSPF (FRR)`, `Routing → Filters (BIRD 3)`, `Routing → BFD & RPKI`).

---

## 7. VPN, PPPoE & Certificates

```text
# WireGuard
/interface wireguard add name=wg0 listen-port=13231
/ip address add address=10.200.0.1/24 interface=wg0
/interface wireguard peers add interface=wg0 public-key="<CLIENT_PUBKEY>" allowed-address=10.200.0.2/32

# Certificates & OpenVPN Server (sertifikat bawaan 'openros-tls' juga langsung tersedia)
/certificate add name=vpn-cert common-name=vpn.domain.tld key-size=2048 days-valid=3650
/certificate sign vpn-cert
/interface ovpn-server server add name=ovpn1 port=1194 mode=ip protocol=tcp default-profile=default certificate=vpn-cert

# PPP & Accel-PPP BRAS PPPoE Server (accel-pppd + shaper HTB/Police/FQ-CoDel + RADIUS CoA/DM)
/ip pool add name=ppp-pool ranges=100.64.0.10-100.64.0.250
/ppp profile add name=paket-50m local-address=100.64.0.1 remote-address=ppp-pool dns-server=1.1.1.1,8.8.8.8 rate-limit=20M/50M
/ppp secret add name=cust01 password=rahasia service=pppoe profile=paket-50m
/interface pppoe-server server add service-name=isp-fiber interface=ether2 default-profile=paket-50m one-session-per-host=yes
```
Pantau sesi live, statistik `accel-cmd show stat`, preview `/etc/accel-ppp.conf`, serta tombol **Kick** melalui **WebFig → PPP → Accel-PPP (BRAS)** atau **WinBox 4 → PPP → Active**.

### IPsec (strongSwan IKEv2 — WinBox 4 & WebFig)
OpenROS-Rust mengintegrasikan **strongSwan (`swanctl`)** secara penuh di seluruh **12 tab WinBox 4** (`IP → IPsec`: *Policies, Peers, Identities, Profiles, Proposals, Groups, Mode Configs, Active Peers, Installed SAs, Keys, Settings, Statistics*) dan **10 tab WebFig** (*Settings* singleton tersinkronisasi), lengkap dengan preset bawaan `default` yang konsisten di WinBox, WebFig, REST, dan CLI:
```text
/ip ipsec profile add name=ike2-prof hash-algorithm=sha256 enc-algorithm=aes-256 dh-group=modp2048
/ip ipsec proposal add name=ike2-prop auth-algorithms=sha256 enc-algorithms=aes-256-cbc pfs-group=modp2048
/ip ipsec peer add name=site-b address=203.0.113.10/32 profile=ike2-prof exchange-mode=ike2
/ip ipsec identity add peer=site-b auth-method=pre-shared-key secret="rahasia-ipsec"
/ip ipsec policy add peer=site-b tunnel=yes src-address=192.168.88.0/24 dst-address=192.168.99.0/24 proposal=ike2-prop
```

### CAPsMAN Wireless Controller (UDP 5246/5247)
Aktifkan **CAPsMAN → Manager → Enabled = yes** di WinBox 4 atau WebFig untuk menjalankan listener CAPWAP UDP `5246`/`5247` serta mengelola seluruh profil **CAP Interface**, **Provisioning**, **Configurations**, **Channels**, **Datapaths**, **Security Cfg.**, **Access List**, **Rates**, **Remote CAP**, **Radio**, dan **Registration Table**.

---

## 8. Monitoring (SNMP & Traffic Flow)

```text
# SNMPv1/v2c
/snmp set enabled=yes contact="noc@domain.tld" location="DC-Jakarta"
/snmp community set public addresses=0.0.0.0/0 read-access=yes
```

- **Traffic Flow (NetFlow v5 / v9 / IPFIX)**: atur melalui WinBox **IP → Traffic Flow** atau WebFig **IP → Traffic Flow**.
- **Log Cepat O(1), Sinkronisasi Timezone & NTP**: pembacaan log di WinBox 4, WebFig, dan `/log print` menggunakan tailing cepat O(1) dengan deduplikasi serta timestamp yang otomatis mengikuti timezone router (`/system clock set time-zone-name=Asia/Jakarta`). Aturan filter log dikelola via **System → Logging → Rules** (`all`, `info`, `warning`, `error`, `critical`, dll.), sementara klien NTP menyinkronkan waktu secara halus (threshold step `150ms`).
- **Diagnostik**: `/ping`, `/tool traceroute`, `/tool torch`, Speed Test, Netwatch, Traffic Monitor, Packet Sniffer, Email SMTP, dan PPPoE AC Scan.

---

## 9. Upgrade Sistem & Paket Ekstra Modular (`.orospkg`)

### Upgrade Online, Channel `testing`, Offline (`apply-changes`) & Rollback
```text
# Upgrade online via GitHub Releases (channel default: stable)
/system package update check-for-updates
/system package update install

# Uji rilis Release Candidate (channel testing, mis. v0.9.1-rc.2)
/system package update set channel=testing
/system package update check-for-updates
/system package update install

# Upgrade offline (v0.9.0+): upload .orospkg ke Files (/rw/files/) lalu klik Apply Changes / jalankan:
# scp openros-rust-0.9.1-x86_64.orospkg admin@<IP-ROUTER>:/files/
/system package apply-changes

# Rollback ke versi sebelumnya
/system package downgrade
```

> **Catatan Upgrade `<= v0.9.0` → `v0.9.1` (Linux `7.3.11` LTS):**
> - Pada router `v0.9.0`, file `.orospkg` yang diunggah ke `Files` harus diterapkan dengan **`/system package apply-changes`** (tombol **Apply Changes** di WinBox/WebFig), bukan reboot biasa.
> - Setelah boot pertama selesai (versi `0.9.1`), jalankan **1× `/system reboot` tambahan** agar kernel **Linux 7.3.11 LTS** aktif. Mulai dari `v0.9.1` ke atas, pergantian kernel otomatis melakukan *one-time reboot* sendiri dari initramfs.

Unduhan paket selalu memakai rilis yang ditanyakan ulang saat itu (GitHub Releases, atau `OPENROS_UPDATE_URL` yang disetel operator di server). URL yang tersimpan di konfigurasi tidak dipakai, sertifikat TLS selalu diperiksa saat mengunduh (`check-certificate=no` hanya berlaku untuk `check-for-updates`), dan paket utama maupun ekstra wajib cocok dengan `SHA256SUMS` rilis yang diambil lewat HTTPS.

### Upgrade dari 0.8.15 atau lebih lama
Rilis sampai 0.8.15 belum memeriksa tanda tangan paket saat boot, jadi periksa sendiri berkas unduhan sebelum diunggah.

1. Di router: `/system backup save` dan `/export`, lalu salin hasilnya ke luar router.
2. Di komputer: unduh `.orospkg` dan `SHA256SUMS` dari halaman rilis, lalu `sha256sum -c --ignore-missing SHA256SUMS`.
3. Unggah `.orospkg` ke **Files** (WinBox, WebFig, atau SFTP).
4. Jalankan `/system reboot`, lalu periksa versi dengan `/system package print`.

Sesudah versi baru terpasang, hanya paket bertanda tangan sah yang diterima.

### Kunci tanda tangan rilis
Setiap paket `.orospkg` ditandatangani dengan kunci privat Ed25519, dan kunci publiknya ditanam ke image yang sama. Router hanya menerima paket dari kunci yang ditanam di versi yang sedang berjalan.

**Membuat** (sekali, di mesin build):
```bash
umask 077
openssl genpkey -algorithm ED25519 -out release.key
openssl pkey -in release.key -pubout -outform DER | tail -c 32 | od -An -tx1 | tr -d ' \n'   # kunci publik (hex)
sudo OPENROS_PKG_SIGN_KEY="$PWD/release.key" bash image/build.sh
```
Pakai variabel yang sama untuk `image/build-extra-pkg.sh` dan `image/build-m90n-iot.sh`. Tanpa variabel itu, build membuat kunci sementara di `~/.cache/openros-rust/pkg-signing.key`. Jangan merilis image berkunci sementara: bila cache hilang, router tidak bisa lagi menerima pembaruan.

**Menyimpan**: jangan taruh kunci privat di repositori, image, atau log CI. Simpan terenkripsi di luar mesin build, dengan satu salinan cadangan offline. Di CI, pakai penyimpan rahasia dan hapus berkasnya sesudah build.

**Mengganti**: router lama hanya percaya kunci lama, jadi perlu satu rilis peralihan yang berisi kunci publik baru tetapi ditandatangani kunci lama.
1. Build rilis peralihan dengan `OPENROS_PKG_SIGN_KEY` menunjuk kunci **baru**.
2. Tanda tangani ulang paket sistemnya dengan kunci **lama**:
```bash
mkdir ulang && tar -xf rilis.orospkg -C ulang
openssl pkeyutl -sign -inkey lama.key -rawin -in ulang/SHA256SUMS -out ulang/SHA256SUMS.sig
tar -cf rilis-peralihan.orospkg -C ulang $(tar -tf rilis.orospkg)
```
3. Buat ulang `SHA256SUMS` rilis untuk berkas yang benar-benar diterbitkan, dengan nama akhirnya. Tanpa ini pembaruan online menolak paket karena checksum tidak cocok.
4. Pasang rilis peralihan di semua router sebelum menerbitkan paket yang hanya ditandatangani kunci baru. Paket ekstra untuk rilis itu dan sesudahnya ditandatangani kunci baru.
5. Coba dulu di satu router cadangan.

Bila kunci lama bocor, pemegangnya bisa membuat paket yang diterima router sampai router itu berpindah kunci. Segera terbitkan rilis peralihan, atau pasang ulang dari image baru.

### 8 Paket Ekstra Modular (OverlayFS)
Pasang online dengan `/system package update download package=<nama>` lalu `/system reboot`, atau upload file `.orospkg` ke **Files**:

| Paket | Deskripsi | Manajemen |
|---|---|---|
| `container` | OCI runtime `crun` + native pull Docker Hub/GHCR | WinBox & WebFig **Container** |
| `proxy-lb` | HAProxy 3.x L4/L7 reverse proxy & load balancer | CLI `/tool proxy-lb`, WebFig **Proxy-LB** |
| `user-manager` | FreeRADIUS 3.x AAA (UDP 1812/1813) | WinBox & WebFig **User Manager** |
| `iot` | Mosquitto MQTT broker (TCP 1883) | WinBox & WebFig **IoT (MQTT)** |
| `ups` | NUT UPS daemon (`upsd`, `upsc`) | WinBox & WebFig **System → UPS** |
| `gps` | `gpsd`, `gpspipe`, `gpsctl` | WinBox & WebFig **System → GPS** |
| `ipv6-ra` | `radvd` IPv6 Router Advertisement (SLAAC) | WinBox & WebFig **IPv6 → ND** |
| `extra-tools` | `iperf3`, `mtr`, `ethtool`, `socat`, `conntrack`, `lsof`, `dig` | SSH / Web Terminal |

### User Manager (FreeRADIUS 3.x) di WebFig & WinBox 4
1. Pasang paket ekstra `user-manager` lalu reboot:
   ```text
   /system package update download package=user-manager
   /system reboot
   ```
2. Buka menu **User Manager** di WebFig (`#user-manager`) atau WinBox 4:
   - **Limitations**: buat batas kecepatan & sesi (`rate-limit-rx`/`tx` → `Mikrotik-Rate-Limit`, `session-limit` → `Session-Timeout`, `ip-pool` → `Framed-Pool`).
   - **Profiles** & **Profile Limitations**: buat profil paket lalu hubungkan profil ke limitation.
   - **Routers (NAS)**: daftarkan IP router klien PPPoE/HotSpot beserta `shared-secret` (`127.0.0.1` otomatis tersedia).
   - **Users**: buat akun pelanggan dan pilih **Profile** (atau hubungkan lewat **User Profiles**).
3. Setiap perubahan otomatis menyinkronkan `/rw/etc/freeradius/{clients.conf,users}` dan me-reload FreeRADIUS. Uji login langsung lewat tab **Overview & Test (`radtest`)** atau pantau sesi aktif di **Sessions (Live)** dan log di **Config & Logs**.

Contoh **Proxy-LB (HAProxy)** via CLI:
```text
/tool proxy-lb backend add name=app_pool balance=roundrobin servers="s1=192.168.88.10:80,s2=192.168.88.11:80"
/tool proxy-lb frontend add name=http_in bind-address=* bind-port=8080 mode=http default-backend=app_pool
/tool proxy-lb set enabled=yes maxconn=4096
/tool proxy-lb apply
```

---

## 10. REST API

```bash
# Opsi -k melewati pemeriksaan sertifikat self-signed; pakai hanya di jaringan tepercaya.
# GET IP Addresses
curl -k -u admin: https://192.168.88.1/rest/ip/address

# PUT (add)
curl -k -X PUT -u admin: -H "X-OpenROS-Request: 1" -H "Content-Type: application/json" \
  -d '{"address":"10.0.0.1/24","interface":"ether2"}' \
  https://192.168.88.1/rest/ip/address

# PATCH (set)
curl -k -X PATCH -u admin: -H "X-OpenROS-Request: 1" -H "Content-Type: application/json" \
  -d '{"comment":"DMZ"}' \
  https://192.168.88.1/rest/ip/address/*1

# POST /rest/exec (CLI command)
curl -k -X POST -u admin: -H "X-OpenROS-Request: 1" -H "Content-Type: application/json" \
  -d '{"command":"/system resource print"}' \
  https://192.168.88.1/rest/exec

# Hybrid Routing, Accel-PPP BRAS, CAPsMAN, User Manager & Security SBOM/CVE/KEV
curl -k -u admin: https://192.168.88.1/rest/routing/bird/status
curl -k -u admin: https://192.168.88.1/rest/routing/frr/status
curl -k -u admin: https://192.168.88.1/rest/ppp/accel/status
curl -k -u admin: https://192.168.88.1/rest/caps-man/status
curl -k -u admin: https://192.168.88.1/rest/user-manager/status
curl -k -u admin: https://192.168.88.1/rest/system/security/sbom
curl -k -u admin: https://192.168.88.1/rest/system/security/cve-kev
curl -k -X POST -u admin: -H "X-OpenROS-Request: 1" https://192.168.88.1/rest/system/security/cve-kev/scan
```

---

## 11. Security Hardening, Hardware/WWAN, Adaptive Memory, RoMON & Portal Web (v0.8.5–v0.9.0+)

- **Pembaruan Pasca-`v0.9.0` (`main` / Persiapan `v0.9.1` — PR #100–#155)**:
  - **Paritas DNS, IPv6 Mangle & VRF (PR #153–#155, oleh @mandelaxx)**: Entri `/ip dns static` A/AAAA ganda dengan nama sama dijawab bersama dengan TTL default RouterOS `86400s` (`1d`), dukungan penuh aksi/matcher IPv6 mangle (`mark-connection`/`mark-packet`/`mark-routing`, `connection-mark`/`packet-mark`/`routing-mark`, `no-mark` & negasi `!`), serta alokasi otomatis routing table ID unik untuk setiap VRF mulai `100` dengan validasi ID reserved/duplikat sebelum netlink.
  - **Hardening Lanjutan (PR #100, #103, #114, #115, #117, #123, #130, #132, #136, #140, #141, #143, #145, #150, oleh @dulcode)**: Enkripsi layanan manajemen & kunci HTTPS unik per router baru, batas koneksi per-sumber & timeout pra-login, streaming upload file REST langsung ke disk, default WAN drop untuk IPv6 LAN serta VLAN/PPPoE di port WAN, isolasi per-rule saat hostname firewall gagal resolve, hak `policy` wajib untuk manajemen paket, unprivileged downloader untuk mail & security lookup, pembatasan admin/SSH cloud-init, direktori SSH key milik root, interface nonaktif dengan DHCP client tetap down, penghapusan akun PPP tanpa password dari file login, serta validasi ketat UPS/RADIUS/interface/queue/OSPF.

- **Security Baseline & Major Feature Update (`v0.9.0` — 80/80 Security Audit Remediation + PR #38–#152)**:
  - **Tanda Tangan Paket Ed25519 & Plaintext LAN Gate (PR #54, #81)**: Seluruh paket `.orospkg` (core maupun extra) kini ditandatangani dengan Ed25519 (`SHA256SUMS.sig`) dan diverifikasi *fail-closed* oleh `openros-verify` di initramfs; listener plaintext `www`/`api`/`winbox` menerapkan gerbang provisioning LAN saat first-boot.
  - **Hardening Autentikasi, RBAC & Konfigurasi (Tahap 1–3, 7–8 + GHSA-2v52-v4c2-932j + PR #55, #61, #63, #64, #70, #75)**: Tolak sandi kosong di semua layanan jaringan (khusus konsol lokal), UID SSH stabil tanpa reuse & blokir `scp -O` di container shell, redaksi `Policy::Sensitive` menyeluruh di CLI/REST/ROSAPI/export, kunci backup acak per perangkat, verifikasi PBKDF2/EC-SRP5 di luar lock global, Safe Mode per-sesi dengan auto-rollback saat WinBox putus, `/import` atomik + komentar multi-baris, validasi username REST generic & HAProxy `proxy-lb`.
  - **Firewall Fail-Closed, IPv6 & Layanan Jaringan (Tahap 4–6, 9 + PR #56, #58, #59, #60, #62, #67, #71, #77, #78, #82)**: Pre-validasi `nft -c` + last-known-good & emergency ruleset, default WAN firewall khusus instalasi baru/reset multi-port, chain IPv6 `mangle`/`raw` lengkap & seluruh 8 nilai `reject-with`, validasi DNS upstream TXID/question/peer & loop guard `QR=1`, proteksi DHCPv4 `DECLINE`/`RELEASE`/static reservation & relay lintas interface, SNTP connected-socket + originate nonce, pembatasan tabel & debounce disk RoMON/MNDP/CAPsMAN, hardening container non-root termasuk migrasi upgrade, serta validasi injeksi `pppd`/`swanctl.conf`/`frr.conf`/`accel-chap-secrets`.
  - **QoS Burst, Live Stats, BGP Session & WinBox (PR #38, #53, #57, #65, #66, #68, #72–#74, #76, #79, #83)**: Queue `burst-limit`/`burst-threshold`/`burst-time`, statistik live `/queue simple print stats`, `fq_codel` sebagai default leaf qdisc, counter & rate Firewall Connections di WinBox, sinkronisasi uptime/waktu BGP dengan system clock + `/routing/bgp/session`, fix ID objek pertama `*FFFFFFFF` di WinBox, serta script `:find` dengan `nil` & presedensi `* / %`.

- **Pembaruan `v0.8.6`–`v0.8.15` (Package-Only)**:
  - **SSH & WinBox Auth Sync (`v0.8.6`)**: Perbaikan regresi `pbkdf2_sha256` double-hash di `sync_ssh_passwd` menggunakan `ssh-hash` (`$6$` ter-redact), diagnostik gagal login WinBox, dan pembersihan spam log `[24, 1]` / `[65]`.
  - **Event-Script Hardening & Log Masking (`v0.8.7`, `v0.8.9`)**: `traffic-monitor` & `netwatch` berjalan ketat sebagai `owner` asli; manajemen `/user` & `/user/group` diblokir dari script event (termasuk milik `full`); password di dalam string `on-event="..."` disamarkan di `/log`; user yang sedang login dilarang menurunkan `group` dirinya sendiri; host key Dropbear persisten di `/rw/etc/dropbear` (**PR [#27](https://github.com/dionipe/OpenROS-Rust/pull/27)**, oleh @idpanyoet).
  - **REST API `GET` Read-Only (`v0.8.8`)**: Path `/rest/...` dengan verb mutasi atau `=` ditolak `405 Method Not Allowed` pada HTTP `GET`.
  - **Live Package Update Progress & Cancel (`v0.8.10`)**: Progres unduhan real-time & tombol `Cancel` di WinBox, WebFig, REST, dan terminal.
  - **FTLC Native Helpers, I2C/SMBus, 4G/5G WWAN & M90n-1 IoT (`v0.8.11`, PR [#28](https://github.com/dionipe/OpenROS-Rust/pull/28), oleh @wenasong)**: 4 helper ELF statis (`openros-romon-tx/rx`, `openros-torch-cap`, `openros-rawio`), kontrol daya M.2 pure-Rust (`/system i2c`), `/interface lte`, dan profil bare-metal Lenovo ThinkCentre M90n-1 Nano IoT.
  - **WinBox `Traffic Monitor` Owner & Unique IPv4 IDs (`v0.8.12`, PR [#29](https://github.com/dionipe/OpenROS-Rust/pull/29) & [#30](https://github.com/dionipe/OpenROS-Rust/pull/30))**: Stempel `owner` di WinBox Traffic Monitor & CLI `enable` (@bembenk18), serta `merge_ipv4_records()` untuk mencegah duplikasi ID `/32` P2P di WinBox (@arunnurhuda).
  - **BGP Dynamic Route Flags, Filter Dropdowns & RTBH (`v0.8.13`, PR [#31](https://github.com/dionipe/OpenROS-Rust/pull/31), oleh @arunnurhuda)**: Route BGP tampil `DAb`, RTBH `set blackhole yes` → `dest = RTD_BLACKHOLE;`, filter BGP Session menampilkan nama chain asli, dan handler dropdown chain WinBox `[44, 80]`.
  - **RouterOS-Style Terminal Pager (`v0.8.14`, PR [#32](https://github.com/dionipe/OpenROS-Rust/pull/32), oleh @arunnurhuda)**: Pager interaktif `-- [Q quit|D dump|up|down]` di CLI/SSH, WinBox Terminal, dan WebFig Terminal (dengan `without-paging` dan bypass `X-OpenROS-Live: 1`).
  - **WinBox 4 Interface List Members, `/ip service` Available From & Address-List CIDR (`v0.8.15`, PR [#33](https://github.com/dionipe/OpenROS-Rust/pull/33), [#34](https://github.com/dionipe/OpenROS-Rust/pull/34) & [#35](https://github.com/dionipe/OpenROS-Rust/pull/35), oleh @rizkybs70)**: Handler `[20, 91]` & tab WebFig, encode/decode `M6` Available From di `/ip service`, dan tampilan CIDR `s8` firewall address-list.

- **MIT License Notices & `rustls-pemfile` Removal (`v0.8.5`)**: Menambahkan `LICENSE` dan `THIRD_PARTY_NOTICES.md` (atribusi MIT `PawanOsman/OpenROS`, **Issue [#16](https://github.com/dionipe/OpenROS-Rust/issues/16)**) yang ikut dibundel ke `/usr/share/doc/openros/` pada setiap image rilis, serta menghapus dependency unmaintained `rustls-pemfile` (`RUSTSEC-2025-0134`) dengan migrasi ke `rustls::pki_types::pem::PemObject` (**PR [#15](https://github.com/dionipe/OpenROS-Rust/pull/15)**, oleh @AASHS25).

- **Adaptive Memory Management & OOM Protection (`v0.8.0`)**: Tier `conntrack` khusus RAM 128 MB (`≤ 192 MiB → 16.384` entri, `hashsize` `[4.096 .. 1.048.576]`), `tmpfs` adaptif berbasis persen `MemTotal` (`/run`, `/tmp`, `/mnt/overlay`, fallback `/rw`), perluasan `zram` swap hingga `< 512 MiB` RAM + `vm.swappiness=60`, proteksi `oom_score_adj` (`openrosd`/`dropbear` `-500`, `BIRD 3`/`FRR`/`charon` `-200`), peringatan dini `system,warning` ke `/log` bila `MemAvailable < max(16 MiB, 10% RAM)`, serta perapian Clippy `tick.is_multiple_of(8)` (PR [#14](https://github.com/dionipe/OpenROS-Rust/pull/14), oleh @AASHS25).

- **SFP/SFP+/SFP28 DDM Diagnostics (`v0.7.23` — PR [#13](https://github.com/dionipe/OpenROS-Rust/pull/13), oleh @AASHS25)**: Perintah `/interface ethernet monitor <iface>` kini menampilkan field `sfp-*` yang kompatibel dengan RouterOS (identitas modul, vendor, panjang link SM/OM1–OM3/copper, suhu, tegangan, bias Tx, daya Tx/Rx dBm, `sfp-rx-loss`, `sfp-tx-fault`, dan `eeprom-checksum`) melalui `ethtool` generic-netlink murni safe Rust (SFF-8472, `CONFIG_ETHTOOL_NETLINK=y`). Tersedia lewat CLI, REST, dan ROSAPI.

- **WebFig UI Fixes (`v0.7.22` — PR [#12](https://github.com/dionipe/OpenROS-Rust/pull/12), oleh @idpanyoet)**: Mencegah kedipan halaman login saat melanjutkan sesi WebFig tersimpan, memperbaiki hilangnya kolom tabel `Interfaces` saat dicentang/urut/filter (`renderLiveIfacesTable()`), serta menyinkronkan checkbox select-all di header tabel.

- **Firewall Boot Resilience (`v0.7.21` — Issue [#9](https://github.com/dionipe/OpenROS-Rust/issues/9))**: Migrasi otomatis parameter historis `place-before` saat memuat `config.json` maupun restore backup (IPv4 & IPv6), penerapan ruleset firewall secara resilient (`render_nftables_resilient` / `apply_nftables_resilient`) sehingga satu aturan invalid tidak mematikan seluruh firewall, serta pencatatan seluruh peringatan dan kegagalan `nft` ke konsol (`stderr`) dan `/log` (`firewall,warning` / `firewall,error`).

- **Audit Security & Stability Hardening (`v0.7.0`–`v0.7.20`)**:
  - **100% Audit Tuntas (253 / 253)**: **8/8 Critical**, **127/127 High**, dan **118/118 Medium** selesai (Batches 1–12 + Medium Batches 1–10), termasuk dukungan boot **128 MB RAM** (`zram` swap & initramfs LZMA2 `dict=1MiB`, PR #6), Hotspot **`table inet openros_hotspot`** & `CONFIG_NFT_FIB_*` (PR #8), dan kompatibilitas **aplikasi MikroTik Android** (PR #11).
  - **Medium Batches 3–10 (`v0.7.13`–`v0.7.20`)**: Persistensi lease DHCPv4, `DHCPDECLINE`, opsi kustom DHCP, durasi gabungan (`1h30m`, `1w`), DNS TCP:53 + TTL dinamis + `SERVFAIL` + lookup upstream async, DHCPv6 `IA_PD` unik + `REBIND`/`RELEASE`/`INFO`, BGP/OSPF live status & alias RouterOS v7, reload `vxlan`/`bonding`/`macvlan`, `radutmp` User Manager, isolasi env/mount container, rollback upgrade atomik + set `.bak` cocok, BIOS Live ISO (`liveiso=1`), validasi `< 180 MiB`, SCP `-O`/`-p`/read-only guard, perbaikan WebFig (`P-08`–`P-15`, `U-01`), IPFIX v10, MNDP per-interface, scheduler skrip/startup, `print where`, `:len`/`:typeof`/`:pick`, serta penolakan eksplisit fitur yang belum didukung.
  - **RBAC & Management Plane**: Penegakan `Policy::Write` dan `Policy::Policy` terpusat pada CLI/SSH/IPC, WinBox 4, WebFig/REST, dan RouterOS Binary API; penyamaran otomatis password/secret/PSK pada `/log`; hak akses `0600` untuk `config.json`; pengelolaan listener dinamis `/ip service` (`winbox`, `www`, `www-ssl`, `api`, `api-ssl`, `ssh`) beserta filter CIDR `address=` di semua layanan; verifikasi SHA-256 murni Rust untuk unduhan `.orospkg`; serta `scp -O` otomatis ke `/rw/files`.
  - **Firewall, Routing & VPN**: Allowlist ketat parameter firewall & dukungan `place-before=`, konsistensi `disabled=yes` pada seluruh tabel, rute blackhole & ECMP, policy routing `lookup-only-in-table`, perbaikan IPsec initiator/responder PSK + proposal + auto-load boot, validasi WireGuard `allowed-address`/`listen-port`, diff-based reload PPP/VPN tanpa memutus sesi aktif, OpenVPN `push "topology subnet"`, format pool `accel-ppp` (`A.B.C.D-H`) & `accel-cmd -H 127.0.0.1`, DHCPv6 multicast `ff02::1:2`, ACL `addresses=` per community SNMP, dan `/ping` non-blocking.
- **L2 RoMON (`v0.6.x`)**:
  - Mendukung **RoMON** (`EtherType 0x88BF`) dua arah untuk discovery & ping antar router MikroTik/OpenROS melalui WinBox 4 (**Tools → RoMON**), WebFig, REST (`/rest/tool/romon/discover`), dan CLI (`/tool romon set enabled=yes id=...`).
- **Public-IP Hardening (`v0.5.0`–`v0.5.9`)**:
  - Akun `root` SSH terkunci permanen (`/sbin/nologin` + Dropbear `-w`); blank password (`-B`) otomatis dimatikan begitu password `admin` diset.
  - Shell escape (`!cmd` / `sh`) dimatikan secara default (opt-in hanya via `/rw/etc/openros/allow-shell-escape`); gunakan perintah native live-stream PTY: `/ping`, `/traceroute`, `/tool iperf3 <host> [time=10] [parallel=4]`.
  - **Unified REST Security Guard (`v0.5.9`)**: brute-force lockout (5× gagal login → ban 300 detik / HTTP 429) dan CIDR whitelist enforcement `/ip service` diterapkan secara terpusat di seluruh endpoint `/rest/*` termasuk `POST /rest/exec/stream`, dengan pemisahan aturan per-service (`www` vs `www-ssl`) agar `0.0.0.0/0` pada `www-ssl` tidak meloloskan pembatasan `www` (serta `allow-address` pada `/graphs/`).
  - Kernel sysctl hardening otomatis saat boot (`tcp_syncookies=1`, `rp_filter=2`, no redirects/source-route).
- **Portal Web Terintegrasi (Top Bar & Sidebar WebFig)**:
  - **MRTG / Graphing**: `https://<router-ip>/graphs/` (alias `/graph`, `/mrtg`) & **Tools → Graphing (MRTG)** di WebFig / WinBox 4 (`[25, 1..=10]`).
  - **User Manager**: `https://<router-ip>/userman` (alias `/um`) untuk Admin Management & Customer Self-Service.
- **WebFig Security & CVE/KEV**: Buka **System → Security & CVE/KEV** untuk melihat inventaris **CycloneDX 1.5 SBOM** (`/etc/openros/sbom.json`), menjalankan **Scan Live CVE / KEV** (OSV.dev + katalog resmi CISA KEV), mengekspor SBOM JSON, dan melihat rekomendasi fast-rebuild.
- **CLI / Build Host**:
```bash
# Audit SBOM + OSV.dev + CISA KEV
python3 scripts/cve_kev_audit.py --generate-sbom --scan \
  --json-out website/assets/security-status.json \
  --md-out build/cve-kev-report.md

# Fast-Rebuild terarah (~1-2 menit untuk Rust/Libs tanpa compile ulang kernel)
sudo bash scripts/fast-security-rebuild.sh --rust-only <crate> --audit
sudo bash scripts/fast-security-rebuild.sh --libs-only openssl curl --audit
sudo bash scripts/fast-security-rebuild.sh --kernel 7.3.2 --audit
```
- **GitHub Actions Harian**: `.github/workflows/security-cve-kev.yml` memindai dependensi setiap hari (02:00 UTC) dan menandai jika ada **CISA KEV** aktif.

---

*OpenROS-Rust adalah proyek independen dan tidak berafiliasi dengan MikroTik. RouterOS dan WinBox adalah merek milik MikroTik.*
