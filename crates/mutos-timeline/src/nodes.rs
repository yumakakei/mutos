// SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-or-later
//
// This file is part of MUTOS. The SPDX lines name its copyright holder and its
// license, in the machine-readable form of the REUSE specification: the GNU
// Affero General Public License, version 3 or any later version
// (LICENSES/AGPL-3.0-or-later.txt).

//! The nodes of the quadrature of Gauss and Legendre. Written by `scripts/quadrature_nodes.py`; do not edit.

/// The twelve nodes above 0 of the rule of 24, each with its weight, which the node as far below 0 has too: the two
/// parts of each number as the bits of binary64s.
pub const NODES: [[u64; 4]; 12] = [
    [
        0x3FB0_6608_53ED_A2E8,
        0xBC51_F54A_92EF_73F6,
        0x3FC0_6047_5E76_3736,
        0xBC45_A427_6454_F688,
    ],
    [
        0x3FC8_7695_42B9_4F8D,
        0xBC3B_E342_5667_8533,
        0x3FC0_1B71_17CF_8BD8,
        0xBC5D_6AE3_0DEC_6404,
    ],
    [
        0x3FD4_29A8_C588_E910,
        0xBC79_E340_F409_ACB4,
        0x3FBF_25CB_CE1D_1FF6,
        0xBC0D_A288_7683_5A78,
    ],
    [
        0x3FDB_C345_D81E_24B5,
        0x3C69_E53B_03A9_090B,
        0x3FBD_91C7_8ACB_1B2D,
        0x3C43_E101_2FC5_BDF6,
    ],
    [
        0x3FE1_7417_BAC4_D72B,
        0xBC7F_2D21_BEC5_339A,
        0x3FBB_8177_BA4A_68DC,
        0x3C1E_5A06_6E72_EF90,
    ],
    [
        0x3FE4_BD2E_E5FA_1086,
        0x3C7B_5B49_BA9F_6DF2,
        0x3FB8_FD89_3644_4B16,
        0x3C51_ED8B_3391_32DD,
    ],
    [
        0x3FE7_AF18_EDB9_DDD6,
        0x3C5D_2CB2_315D_E8F9,
        0x3FB6_108E_F504_463A,
        0x3C3D_095C_89AC_4D39,
    ],
    [
        0x3FEA_3D74_CE0D_3700,
        0xBC7C_F7F6_2CF1_8EA7,
        0x3FB2_C6D5_C2EF_F064,
        0x3C5B_2F53_49BC_312B,
    ],
    [
        0x3FEC_5D84_1864_D0F5,
        0xBC85_7CA3_C258_BAA3,
        0x3FAE_5C62_55D2_5EDA,
        0xBC47_E75B_75CE_FE7F,
    ],
    [
        0x3FEE_0658_5A70_AA4D,
        0xBC86_B234_ADFD_1D8F,
        0x3FA6_AB88_4F57_C979,
        0xBC3D_242A_BBCE_A665,
    ],
    [
        0x3FEF_30F9_F0CB_F876,
        0x3C7C_1FD9_6B3B_2DE6,
        0x3F9D_3755_1448_6F1D,
        0xBC0B_EEE5_0CEC_BE48,
    ],
    [
        0x3FEF_D892_DE69_1982,
        0x3C8C_8DCF_41A8_80B6,
        0x3F89_465B_D311_2202,
        0xBC27_78E0_43A7_E317,
    ],
];
