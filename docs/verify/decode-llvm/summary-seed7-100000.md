# ounce-core decoder vs LLVM (100000 words)

| check | words | share |
|---|---:|---:|
| both accept | 32176 | 32.18% |
| both reject | 59738 | 59.74% |
| ounce accepts, LLVM rejects | 0 | 0.00% |
| LLVM accepts, ounce rejects | 8086 | 8.09% |

## Words ounce-core accepts but LLVM (all extensions on) rejects

None.

## Words LLVM accepts but ounce-core rejects (top LLVM mnemonics)

sttp 636, ldtp 557, stgp 276, ldtnp 191, sttnp 179, ld1w 132, st1w 128, ld1h 112, st1h 104, subg 101, ld1d 97, addg 96, fcmla 91, ld1b 88, ldff1w 87, ldff1h 83, st1d 83, ldff1sh 83, cbeq 81, cbne 80, cbgt 77, st1b 74, ld1sh 71, ldff1b 67, cmpls 66, stltxr 65, cbhi 61, stlur 61, cblt 58, ldff1sw 57, ld1rb 55, ldapur 55, ldatxr 53, cblo 51, ldff1sb 50, ld1sw 49, cmplo 47, sttxr 46, ldtxr 45, stzg 43

## Which LLVM mnemonics each ounce-core instruction kind lines up with (words both accept)

- `AddSubCarry` (3): adcs 3
- `AddSubImm` (1582): sub 404, adds 390, subs 386, add 375, cmn 19, cmp 8
- `AddSubReg` (1050): sub 276, adds 255, add 248, subs 231, neg 13, cmp 11, cmn 10, negs 6
- `Adr` (3138): adrp 1594, adr 1544
- `AtomicRmw` (102): ldumin 4, lduminal 4, ldsetalh 3, ldclral 3, ldsetal 3, ldclra 2, swpb 2, ldsmaxalh 2, ldsmina 2, ldsmaxlh 2, swpah 2, ldaddab 2
- `Bfdot` (14): bfdot 14
- `Bfmlal` (6): bfmlalb 5, bfmlalt 1
- `Bitfield` (360): bfxil 77, ubfx 65, sbfx 58, sbfiz 56, bfi 51, ubfiz 47, asr 5, lsr 1
- `BranchCond` (213): b.le 17, b.pl 17, b.vc 17, b.lo 16, b.hi 15, b.vs 15, b.lt 14, b.hs 14, b.mi 14, b.gt 13, b.al 12, b.ge 11
- `BranchImm` (3115): b 1567, bl 1548
- `Brk` (4): brk 4
- `Cas` (14): cas 3, casa 2, casalh 2, casl 2, caslh 1, cash 1, casal 1, casah 1, casalb 1
- `Casp` (1): casp 1
- `CompareBranch` (1590): cbz 802, cbnz 788
- `CondCompare` (57): ccmp 35, ccmn 22
- `CondSelect` (93): csel 29, csinc 23, csinv 20, csneg 17, cinc 2, cinv 1, cneg 1
- `Crc32` (5): crc32b 2, crc32cw 1, crc32cb 1, crc32ch 1
- `Crypto` (9): sha256su1 2, sha256h2 2, sha512h2 2, sha1p 1, sha256h 1, sha1m 1
- `Divide` (4): sdiv 4
- `Extract` (60): extr 57, ror 3
- `Fcadd` (4): fcadd 4
- `Fcmla` (37): fcmla 37
- `FpAbd` (1): fabd 1
- `FpCondCompare` (35): fccmp 18, fccmpe 17
- `FpCondSelect` (41): fcsel 41
- `FpData2` (14): fsub 5, fnmul 3, fmaxnm 2, fadd 2, fmin 1, fdiv 1
- `FpData3` (301): fnmadd 81, fmsub 80, fmadd 71, fnmsub 69
- `FpFixedConv` (30): ucvtf 14, scvtf 8, fcvtzs 6, fcvtzu 2
- `FpFixedConvHalf` (7): ucvtf 2, fcvtzs 2, scvtf 2, fcvtzu 1
- `FpHalfMinMax` (3): fminnm 3
- `FpIntConv` (1): fcvtps 1
- `FpIntConvHalf` (1): fcvtas 1
- `FpLoadStoreImm` (394): ldr 208, str 186
- `FpRound` (2): frintm 1, frintp 1
- `FpScalarThreeSame` (23): facge 5, fcmeq 5, frecps 4, fcmgt 4, frsqrts 2, fmulx 1, fcmge 1, facgt 1
- `FpScalarTwoMisc` (1): fcmlt 1
- `LoadAuth` (92): ldraa 47, ldrab 45
- `LoadLiteral` (2408): ldr 2017, ldrsw 391
- `LoadStoreExclusive` (783): ldlar 57, stxr 52, ldxr 52, stlr 50, stlxr 48, ldar 47, ldaxr 46, stllr 41, stllrb 29, stxrh 28, ldxrh 28, ldxrb 28
- `LoadStoreExclusivePair` (188): ldxp 57, stlxp 50, stxp 41, ldaxp 40
- `LoadStoreImm` (1794): ldrsb 254, str 248, ldrsh 227, ldr 214, ldrb 119, strb 118, ldrh 110, ldrsw 109, strh 92, stur 31, sttr 26, ldursb 25
- `LoadStorePair` (1816): ldp 603, stp 563, ldpsw 280, stnp 203, ldnp 167
- `LoadStoreRcpc` (139): ldapursb 27, stlur 26, ldapur 22, ldapursh 18, stlurh 13, stlurb 12, ldapursw 8, ldapurb 7, ldapurh 6
- `LoadStoreReg` (81): ldrsb 16, ldr 15, ldrsh 14, str 11, strh 7, ldrsw 5, ldrh 5, ldrb 5, strb 3
- `LogicalImm` (1080): orr 283, eor 281, and 269, ands 228, tst 12, mov 7
- `LogicalReg` (2398): and 331, eor 324, orr 315, eon 302, orn 283, ands 277, bic 276, bics 264, tst 18, mvn 8
- `MoveWide` (874): mov 573, movk 301
- `MultiplyAddSub` (95): madd 49, msub 43, mneg 2, mul 1
- `MultiplyHigh` (1): umulh 1
- `MultiplyLong` (89): smsubl 30, smaddl 21, umaddl 18, umsubl 15, smull 2, umull 2, smnegl 1
- `Nop` (508): prfm 498, prfum 10
- `Pacga` (2): pacga 2
- `Pmull` (4): pmull 3, pmull2 1
- `ScalarFixedConv` (14): fcvtzu 9, fcvtzs 3, ucvtf 2
- `Sha3` (89): xar 46, bcax 23, eor3 20
- `ShiftReg` (3): lsl 2, lsr 1
- `SimdByElement` (277): sqdmulh 23, sqrdmlsh 22, sqrdmulh 20, sqdmull 17, sqrdmlah 16, mul 14, smlsl 12, sqdmlal 12, udot 11, mls 11, sudot 10, sqdmlsl 9
- `SimdDupElement` (2): dup 2
- `SimdDupGeneral` (1): dup 1
- `SimdDupScalar` (2): mov 2
- `SimdExt` (19): ext 19
- `SimdFixedConv` (15): ucvtf 7, scvtf 5, fcvtzu 2, fcvtzs 1
- `SimdFpByElement` (111): fmla 25, fmulx 23, fmls 20, fmul 15, fmlal2 9, fmlsl 8, fmlsl2 7, fmlal 4
- `SimdFpThreeSame` (58): frecps 7, fminnmp 6, fmla 4, fminp 4, fmlal 4, fmaxp 3, fabd 3, fcmeq 3, fmls 3, fmulx 2, fcmge 2, fmaxnmp 2
- `SimdFpThreeSameHalf` (25): fcmeq 2, fadd 2, fmaxp 2, fsub 2, fcmge 2, fmin 2, fmls 2, frsqrts 1, fmax 1, fmla 1, frecps 1, fcmgt 1
- `SimdFpTwoMisc` (2): fcmgt 1, frint64z 1
- `SimdFpTwoMiscHalf` (4): frecpe 1, fcmge 1, frintx 1, fcmeq 1
- `SimdInsElement` (12): mov 12
- `SimdLoadStore` (748): str 325, ldr 312, ldur 61, stur 50
- `SimdLoadStoreMulti` (42): st1 25, ld1 17
- `SimdLoadStorePair` (2320): stp 883, ldp 876, stnp 295, ldnp 266
- `SimdLoadStoreQ` (218): ldr 113, str 105
- `SimdLoadStoreReg` (54): str 38, ldr 16
- `SimdLoadStoreSingle` (229): st3 32, ld2 29, ld4 27, st1 27, ld1 25, ld3 25, st2 20, st4 18, ld3r 8, ld4r 8, ld2r 6, ld1r 4
- `SimdLoadStoreStruct` (31): ld4 8, st3 7, ld2 6, st4 4, ld3 3, st2 3
- `SimdLong` (79): uabal 4, saddl 4, umlal 4, uaddl 4, uaddw 3, smull2 3, ssubw 3, smlsl 3, smlsl2 3, sabal2 3, saddw 3, usubw 3
- `SimdMmla` (2): ummla 1, usmmla 1
- `SimdModImm` (18): orr 6, movi 4, bic 3, mvni 3, fmov 2
- `SimdNarrow` (17): rsubhn 6, subhn2 3, addhn2 2, rsubhn2 2, subhn 1, raddhn 1, raddhn2 1, addhn 1
- `SimdPairwiseLong` (1): uaddlp 1
- `SimdPermute` (34): zip2 8, trn1 8, uzp2 7, trn2 6, uzp1 3, zip1 2
- `SimdQNarrow` (1): sqxtun 1
- `SimdSatLong` (11): sqdmull2 4, sqdmlsl 3, sqdmlal 2, sqdmull 1, sqdmlal2 1
- `SimdScalarThreeSame` (45): sqrshl 5, sqdmulh 5, uqshl 4, sqsub 4, sub 4, sqshl 3, urshl 3, uqrshl 3, cmeq 2, sqrdmulh 2, uqsub 2, ushl 2
- `SimdScalarTwoMisc` (4): suqadd 1, fcvtnu 1, fcvtzs 1, fcvtns 1
- `SimdShiftExt` (89): srshr 8, sqshlu 8, ursra 7, uqshl 7, urshr 6, sqshl 6, srsra 6, ssra 5, sli 4, sri 4, sqrshrun 4, usra 3
- `SimdShiftImm` (23): sshr 5, shl 4, shrn 3, ushr 3, sshll 3, ushll 2, ushll2 2, sshll2 1
- `SimdSmov` (1): smov 1
- `SimdTbl` (12): tbl 6, tbx 6
- `SimdThreeSame` (248): sqshl 10, umaxp 10, umin 9, addp 9, cmeq 8, ushl 8, uqadd 8, cmgt 8, cmhi 7, cmhs 7, uhsub 7, uqrshl 7
- `SimdTwoMisc` (4): sqabs 1, fcvtnu 1, rev32 1, scvtf 1
- `SimdVec2D` (1): fsub 1
- `SimdVec4S` (3): fadd 2, fmul 1
- `Sm3` (42): sm3ss1 28, sm3tt1a 4, sm3tt2b 3, sm3tt2a 3, sm3partw2 2, sm4ekey 1, sm3tt1b 1
- `Svc` (1): svc 1
- `Sve` (998): cmphi 74, cmphs 67, mov 57, sel 41, st1b 40, ld1b 32, mla 30, mad 30, cmpgt 29, ldr 28, msb 27, cmpeq 26
- `SystemReg` (56): mrs 37, msr 19
- `TestBranch` (1543): tbnz 775, tbz 768
