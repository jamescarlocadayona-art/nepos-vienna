```bash
#!/usr/bin/env bash
# NepOS Vienna — Phase 8–19 Verification
# Read-only repository audit

set -u

ROOT="$(git rev-parse --show-toplevel 2>/dev/null || pwd)"
cd "$ROOT" || exit 1

REPORT="nepos-phase-8-19-audit.txt"

{
    echo "========================================"
    echo " NepOS Vienna Phase Verification"
    echo "========================================"
    echo "Date: $(date)"
    echo "Repository: $ROOT"
    echo

    echo "========== GIT STATUS =========="
    git status --short 2>/dev/null || true
    echo
    git log -5 --oneline 2>/dev/null || true
    echo

    echo "========== PROJECT STRUCTURE =========="
    find . -maxdepth 3 -type f \
        ! -path './.git/*' \
        ! -path './target/*' \
        | sort
    echo

    echo "========== RUST SOURCE FILES =========="
    find . -type f -name '*.rs' \
        ! -path './target/*' \
        ! -path './.git/*' | sort
    echo

    echo "========== TEST FILES =========="
    find . -type f \
        \( -iname '*test*' -o -iname '*spec*' \) \
        ! -path './target/*' \
        ! -path './.git/*' | sort
    echo

    echo "========== DOCUMENTATION =========="
    find . -type f \
        \( -iname '*.md' -o -iname '*.txt' \) \
        ! -path './target/*' \
        ! -path './.git/*' | sort
    echo

    echo "========== PHASE 8–19 FEATURE SEARCH =========="

    declare -A FEATURES

    FEATURES[8]="user account profile session login logout authentication"
    FEATURES[9]="security permission privilege access control capability"
    FEATURES[10]="process thread scheduler multitasking context switch"
    FEATURES[11]="virtual memory paging page table address space memory protection"
    FEATURES[12]="application runtime executable loader application lifecycle"
    FEATURES[13]="system API SDK syscall interface library"
    FEATURES[14]="package manager install uninstall napp npkg package"
    FEATURES[15]="window manager window focus resize minimize maximize"
    FEATURES[16]="desktop shell taskbar start menu notification quick settings"
    FEATURES[17]="file manager settings notepad calculator paint media player task manager"
    FEATURES[18]="network ethernet wifi TCP IP DNS DHCP socket"
    FEATURES[19]="audio sound driver playback mixer volume audio device"

    for phase in {8..19}; do
        echo
        echo "----------------------------------------"
        echo "PHASE $phase: ${FEATURES[$phase]}"
        echo "----------------------------------------"

        for keyword in ${FEATURES[$phase]}; do
            echo
            echo "Search: $keyword"

            grep -RniI \
                --exclude-dir=.git \
                --exclude-dir=target \
                --exclude='*.lock' \
                -- "$keyword" . 2>/dev/null | head -15 || true
        done
    done

    echo
    echo "========== BUILD CONFIGURATION =========="
    for file in Cargo.toml Cargo.lock Makefile rust-toolchain.toml; do
        if [[ -f "$file" ]]; then
            echo "Found: $file"
        fi
    done

    echo
    echo "========== VERIFICATION REMINDER =========="
    echo "Source-code matches do not prove functionality."
    echo "Each phase requires implementation and test evidence."
    echo "No files were intentionally modified by this audit."

} | tee "$REPORT"

echo
echo "Audit report saved to: $REPORT"
echo "Review the report before assigning phase statuses."
```