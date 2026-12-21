# shellcheck shell=bash
# SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# This file is part of MUTOS. The SPDX lines name its copyright holder and its
# license, in the machine-readable form of the REUSE specification: the GNU
# Affero General Public License, version 3 or any later version
# (LICENSES/AGPL-3.0-or-later.txt).
#
# For ci/targets.sh and ci/measure.sh, which read it: what a program for x86-64
# takes of AVX-512.

# How many instructions on registers of 512 bits a program has, and how many
# gathers and scatters, on one line.
count_vectors() {
    local program=$1
    # On Windows, MSYS2's bash finds a program by its name without .exe too, as
    # llvm-objdump does not.
    [[ ! -f $program.exe ]] || program+=.exe
    llvm-objdump --disassemble --no-show-raw-insn "$program" |
        awk '/%zmm/ { wide++ } /\tvp?(gather|scatter)/ { spread++ } END { print wide + 0, spread + 0 }'
}
