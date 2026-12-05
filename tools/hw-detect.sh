#!/bin/sh
# Hardware inventory for native Linux, WSL (via Windows interop) and
# MSYS/Cygwin. Native Windows: run hw-detect.ps1 instead.
set -eu

have() { command -v "$1" >/dev/null 2>&1; }
sec() { printf '\n[%s]\n' "$1"; }
kv() { printf '%s=%s\n' "$1" "$2"; }
first() { [ -r "$1" ] && head -n1 "$1" | tr -d '\r\n'; }

run_ps1() {
    dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
    ps1=$dir/hw-detect.ps1
    ps=
    for c in powershell.exe /mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe; do
        if [ "$c" = powershell.exe ]; then
            have "$c" && { ps=$c; break; }
        elif [ -x "$c" ]; then
            ps=$c
            break
        fi
    done
    [ -n "$ps" ] || { echo "hw-detect: powershell.exe not found" >&2; return 1; }
    if have wslpath; then
        ps1=$(wslpath -w "$ps1")
    elif have cygpath; then
        ps1=$(cygpath -w "$ps1")
    fi
    "$ps" -NoProfile -ExecutionPolicy Bypass -File "$ps1"
}

detect_linux() {
    kv os linux
    kv kernel "$(uname -r)"
    kv machine "$(first /sys/class/dmi/id/sys_vendor) $(first /sys/class/dmi/id/product_name)"
    kv cpu "$(awk -F': ' '/model name/{print $2; exit}' /proc/cpuinfo 2>/dev/null)"
    kv memory_kib "$(awk '/MemTotal/{print $2}' /proc/meminfo)"

    sec gpu
    if have lspci; then
        lspci -nn | grep -Ei 'vga|3d|display' || true
    else
        for d in /sys/bus/pci/devices/*; do
            case "$(first "$d/class")" in
                0x03*) printf '%s %s:%s\n' "${d##*/}" "$(first "$d/vendor")" "$(first "$d/device")" ;;
            esac
        done
    fi

    sec storage
    if have lsblk; then
        lsblk -dno NAME,MODEL,SIZE
    else
        for b in /sys/block/*; do
            printf '%s %s\n' "${b##*/}" "$(first "$b/device/model")"
        done
    fi

    sec pci
    if have lspci; then
        lspci -nn
    else
        for d in /sys/bus/pci/devices/*; do
            printf '%s %s:%s\n' "${d##*/}" "$(first "$d/vendor")" "$(first "$d/device")"
        done
    fi

    sec usb
    if have lsusb; then
        lsusb
    else
        for d in /sys/bus/usb/devices/*; do
            v=$(first "$d/idVendor")
            [ -n "$v" ] && printf '%s:%s %s\n' "$v" "$(first "$d/idProduct")" "$(first "$d/product")"
        done
    fi

    sec acpi
    for d in /sys/bus/acpi/devices/*; do
        h=$(first "$d/hid")
        [ -n "$h" ] && printf 'acpi=%s | %s\n' "$h" "$(first "$d/description")"
    done

    sec input
    grep '^N: Name=' /proc/bus/input/devices 2>/dev/null || true
}

if grep -qi microsoft /proc/version 2>/dev/null; then
    kv os wsl
    kv kernel "$(uname -r)"
    run_ps1 | tr -d '\r' | grep -v '^os=windows$'
elif [ "$(uname -s)" = Linux ]; then
    detect_linux
else
    run_ps1 | tr -d '\r'
fi
