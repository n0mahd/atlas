#!/usr/bin/env bash
# Bakes the golden VM images the VM journeys boot (e2e/vm/journeys, npm run verify:vm).
#
#   e2e/vm/bake.sh                  bake all three distributions
#   e2e/vm/bake.sh --distro ubuntu  bake one (ubuntu, debian or arch); repeatable
#   e2e/vm/bake.sh --force          bake again even when a golden image exists
#   e2e/vm/bake.sh --usage          show what the cache holds and its size
#   e2e/vm/bake.sh --clean          show the size, then delete the whole cache
#
# Everything lives in ${XDG_CACHE_HOME:-$HOME/.cache}/mixtape-vm/ (about 4.5 GB): one 8G
# golden qcow2 per distribution, made from the stock cloud image (checked against the
# publisher's checksum, then deleted; --force downloads it again), and
# a throwaway SSH key (vm_key, made here, never committed) that only these VMs accept.
# Baking boots each image once under KVM with its cloud-init file from e2e/vm/cloud-init/
# and waits for it to power off. Journeys never write to a golden image: each VM runs on
# a copy-on-write overlay inside its world. Needs /dev/kvm, qemu-system-x86_64, qemu-img,
# ssh-keygen, curl and one of cloud-localds, genisoimage, mkisofs or xorriso.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
cache="${MIXTAPE_VM_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/mixtape-vm}"
timeout_s="${MIXTAPE_VM_BAKE_TIMEOUT:-1800}"
all=(ubuntu debian arch)
distros=()
force=no
action=bake

usage() { sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; }

while [ $# -gt 0 ]; do
  case "$1" in
    --distro) [ $# -ge 2 ] || { usage >&2; exit 2; }; distros+=("$2"); shift 2 ;;
    --distro=*) distros+=("${1#--distro=}"); shift ;;
    --force) force=yes; shift ;;
    --usage) action=usage; shift ;;
    --clean) action=clean; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "bake.sh: unknown argument $1" >&2; usage >&2; exit 2 ;;
  esac
done
[ ${#distros[@]} -gt 0 ] || distros=("${all[@]}")

show_usage() {
  if [ ! -d "$cache" ]; then
    echo "$cache doesn't exist: nothing cached."
    return
  fi
  echo "$cache:"
  du -h --apparent-size "$cache"/* 2>/dev/null | sed 's/^/  apparent /' || true
  du -sh "$cache" | sed 's/^/  on disk  /'
}

case "$action" in
  usage) show_usage; exit 0 ;;
  clean)
    show_usage
    if [ -d "$cache" ]; then
      rm -rf -- "$cache"
      echo "Deleted $cache."
    fi
    exit 0
    ;;
esac

# url, checksum file url, checksum command, file name the checksum file lists
source_of() {
  case "$1" in
    ubuntu)
      echo "https://cloud-images.ubuntu.com/noble/current/noble-server-cloudimg-amd64.img"
      echo "https://cloud-images.ubuntu.com/noble/current/SHA256SUMS"
      echo "sha256sum"
      echo "noble-server-cloudimg-amd64.img"
      ;;
    debian)
      echo "https://cloud.debian.org/images/cloud/bookworm/latest/debian-12-genericcloud-amd64.qcow2"
      echo "https://cloud.debian.org/images/cloud/bookworm/latest/SHA512SUMS"
      echo "sha512sum"
      echo "debian-12-genericcloud-amd64.qcow2"
      ;;
    arch)
      echo "https://geo.mirror.pkgbuild.com/images/latest/Arch-Linux-x86_64-cloudimg.qcow2"
      echo "https://geo.mirror.pkgbuild.com/images/latest/Arch-Linux-x86_64-cloudimg.qcow2.SHA256"
      echo "sha256sum"
      echo "Arch-Linux-x86_64-cloudimg.qcow2"
      ;;
    *) echo "bake.sh: unknown distribution $1 (ubuntu, debian or arch)" >&2; exit 2 ;;
  esac
}

config_of() {
  case "$1" in
    ubuntu) echo "$here/cloud-init/ubuntu-24.04.yaml" ;;
    debian) echo "$here/cloud-init/debian-12.yaml" ;;
    arch) echo "$here/cloud-init/arch.yaml" ;;
  esac
}

need() {
  command -v "$1" >/dev/null 2>&1 || { echo "bake.sh: $1 isn't installed. $2" >&2; exit 1; }
}

preflight() {
  [ "$(uname -m)" = x86_64 ] || { echo "bake.sh: the VM images are x86_64; this machine is $(uname -m)." >&2; exit 1; }
  if [ ! -r /dev/kvm ] || [ ! -w /dev/kvm ]; then
    echo "bake.sh: /dev/kvm is missing or not usable by $(id -un). Turn on virtualisation, load kvm, and add yourself to the kvm group." >&2
    exit 1
  fi
  need qemu-system-x86_64 "Install qemu (Debian/Ubuntu: qemu-system-x86; Arch: qemu-base)."
  need qemu-img "Install qemu-utils (Arch: part of qemu-base)."
  need ssh-keygen "Install openssh."
  need curl "Install curl."
  seed_tool=""
  for t in cloud-localds genisoimage mkisofs xorriso; do
    if command -v "$t" >/dev/null 2>&1; then seed_tool="$t"; break; fi
  done
  [ -n "$seed_tool" ] || {
    echo "bake.sh: no tool to write the cloud-init seed. Install cloud-image-utils (cloud-localds), genisoimage or xorriso (Arch: cdrtools or libisoburn)." >&2
    exit 1
  }
}

make_seed() { # dir out
  local dir="$1" out="$2"
  case "$seed_tool" in
    cloud-localds) cloud-localds "$out" "$dir/user-data" "$dir/meta-data" ;;
    genisoimage|mkisofs) "$seed_tool" -quiet -output "$out" -volid cidata -joliet -rock "$dir/user-data" "$dir/meta-data" ;;
    xorriso) xorriso -as mkisofs -quiet -output "$out" -volid cidata -joliet -rock "$dir/user-data" "$dir/meta-data" ;;
  esac
}

ensure_key() {
  if [ ! -f "$cache/vm_key" ]; then
    ssh-keygen -q -t ed25519 -N '' -C mixtape-vm -f "$cache/vm_key"
  fi
  chmod 600 "$cache/vm_key"
  chmod 644 "$cache/vm_key.pub"
}

download() { # distro -> prints the base image path
  local d="$1" url sums tool name base
  { read -r url; read -r sums; read -r tool; read -r name; } < <(source_of "$d")
  base="$cache/$d.base.qcow2"
  if [ -f "$base" ]; then
    echo "$base"
    return
  fi
  echo "Downloading $url" >&2
  curl -fL --retry 3 --progress-bar -o "$base.part" "$url" >&2
  local want got
  want="$(curl -fsSL --retry 3 "$sums" | awk -v n="$name" '{ f = $2; sub(/^\*/, "", f) } f == n { print $1; exit }')"
  [ -n "$want" ] || { echo "bake.sh: $sums doesn't list $name" >&2; exit 1; }
  got="$("$tool" "$base.part" | awk '{ print $1 }')"
  if [ "$want" != "$got" ]; then
    rm -f "$base.part"
    echo "bake.sh: $name doesn't match its published checksum; deleted it. Try again." >&2
    exit 1
  fi
  mv "$base.part" "$base"
  echo "$base"
}

bake() { # distro
  local d="$1" golden="$cache/$1.golden.qcow2"
  if [ -f "$golden" ] && [ "$force" = no ]; then
    echo "$d: $golden is already baked (--force to bake again)."
    return
  fi
  local base work pub
  base="$(download "$d")"
  work="$cache/bake-$d"
  rm -rf "$work"
  mkdir -p "$work"
  pub="$(cat "$cache/vm_key.pub")"
  local config
  config="$(cat "$(config_of "$d")")"
  printf '%s\n' "${config//@SSH_PUBLIC_KEY@/"$pub"}" >"$work/user-data"
  printf 'instance-id: mixtape-%s-bake-%s\nlocal-hostname: mixtape-%s\n' "$d" "$(date +%s)" "$d" >"$work/meta-data"
  make_seed "$work" "$work/seed.iso"

  qemu-img convert -q -O qcow2 "$base" "$work/golden.qcow2"
  qemu-img resize -q "$work/golden.qcow2" 8G

  echo "$d: running cloud-init under KVM (up to ${timeout_s}s; console: $work/console.log)"
  local status=0
  timeout "$timeout_s" qemu-system-x86_64 \
    -name "mixtape-bake-$d" -machine q35 -accel kvm -cpu host -m 2048 -smp 2 \
    -drive "file=$work/golden.qcow2,if=virtio,format=qcow2" \
    -drive "file=$work/seed.iso,if=virtio,format=raw,readonly=on" \
    -netdev user,id=n0 -device virtio-net-pci,netdev=n0 \
    -device virtio-rng-pci \
    -display none -serial "file:$work/console.log" -no-reboot || status=$?
  if [ "$status" -ne 0 ] || ! grep -q MIXTAPE_BAKE_DONE "$work/console.log"; then
    if [ "$status" -eq 124 ]; then
      echo "$d: cloud-init didn't finish within ${timeout_s}s." >&2
    else
      echo "$d: the bake failed (qemu exit $status, or cloud-init never reached the end)." >&2
    fi
    echo "--- last 60 lines of $work/console.log ---" >&2
    tail -n 60 "$work/console.log" >&2 || true
    exit 1
  fi
  mv "$work/golden.qcow2" "$golden"
  chmod 444 "$golden"
  # The golden image stands alone; the download is only needed to bake again (--force).
  rm -rf "$work" "$base"
  echo "$d: baked $golden"
}

preflight
mkdir -p "$cache"
chmod 700 "$cache"
ensure_key
for d in "${distros[@]}"; do
  source_of "$d" >/dev/null
  bake "$d"
done
show_usage
