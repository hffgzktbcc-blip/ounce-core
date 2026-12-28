// Adapter between docs/verify/insn-fuzzer/fuzz_host.c (built with -DFUZZ_HOST_MODEL) and the C snapshot of
// Arm's Sail model (rems-project/sail-arm, arm-v9.4-a). It sets the registers, runs one word with the model's
// ExecuteA64 and reads them back. The model runs at EL3 as it comes out of reset, with SVE enabled and a 128-bit
// vector length (the only length Ounce-Core models). No memory is touched: the caller sends no SVE load or store.
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/wait.h>
#include <unistd.h>
#include "sail.h"
#include "rts.h"
#include "model_types.h"   // struct zProcState and enum zFeature, cut from armv9.c by build.sh

struct zbits64 { uint64_t zbits; };   // every register struct used below is one 64-bit field
extern struct zProcState zPSTATE;
extern struct zbits64 zFPCR, zFPSR, zZCR_EL3, zCPTR_EL3, zESR_EL3;
extern sail_int zSEE;
extern bool have_exception;
extern sail_string *throw_location;
// The model's Sail exception, as armv9.c declares it. Only the kind is read.
enum kind_zexception { Kind_zError_ConstrainedUnpredictable, Kind_zError_ExceptionTaken, Kind_zError_ImplementationDefined,
    Kind_zError_ReservedEncoding, Kind_zError_SError, Kind_zError_See, Kind_zError_Undefined, Kind_zError_Unpredictable };
struct zexception { enum kind_zexception kind; };
extern struct zexception *current_exception;
struct zfeature_table { size_t len; bool *data; };   // the model's zz5vecz8z5boolz9, indexed by znum_of_Feature
extern struct zfeature_table zFeatureImpl;
int64_t znum_of_Feature(enum zFeature);

void model_init(void);
unit z__InitSystem(unit);
unit z__SetConfig(const_sail_string, sail_int);
unit zExecuteA64(uint64_t);
int64_t zCurrentVL_read(unit);
unit zX_set(sail_int, int64_t, sbits);
sbits zX_read(sail_int, int64_t);
unit zZ_set(sail_int, sail_int, lbits);
void zZ_read(lbits *, sail_int, sail_int);
unit zP_set(sail_int, sail_int, lbits);
void zP_read(lbits *, sail_int, sail_int);

static struct zProcState reset_state;
static sail_int num, width;
static lbits vec;

// The chip's feature set. The model implements features up to Armv9.4, more than the chips it is compared with, so a
// word of a missing feature ran in the model and was UNDEFINED on the chip. Each feature here is set in the model's
// table to what the chip lists in /proc/cpuinfo, or in SAIL_CHIP_FEATURES (the same words) on another machine. With
// neither, the model is left as configured.
static const struct { const char *name; enum zFeature feature; } chip_features[] = {
    {"sve2", zFEAT_SVE2}, {"sveaes", zFEAT_SVE_AES}, {"svepmull", zFEAT_SVE_PMULL128},
    {"svebitperm", zFEAT_SVE_BitPerm}, {"svesha3", zFEAT_SVE_SHA3}, {"svesm4", zFEAT_SVE_SM4},
    {"svei8mm", zFEAT_I8MM}, {"svebf16", zFEAT_BF16}, {"ebf16", zFEAT_EBF16}, {"svef32mm", zFEAT_F32MM},
    {"svef64mm", zFEAT_F64MM}, {"sve2p1", zFEAT_SVE2p1}, {"sveb16b16", zFEAT_SVE_B16B16},
    {"sme", zFEAT_SME}, {"smefa64", zFEAT_SME_FA64}, {"smef64f64", zFEAT_SME_F64F64},
    {"smei16i64", zFEAT_SME_I16I64}, {"smef16f16", zFEAT_SME_F16F16}, {"sme2", zFEAT_SME2}, {"sme2p1", zFEAT_SME2p1},
};
static char feature_report[1024];

static pid_t report_pid;
// A child that fails a model assertion leaves through exit() too; only the harness itself prints.
static void report_features(void) { if (getpid() == report_pid) fputs(feature_report, stderr); }

static void use_chip_features(void) {
    static char line[8192];
    const char *list = getenv("SAIL_CHIP_FEATURES"), *from = "SAIL_CHIP_FEATURES";
    if (!list) {
        FILE *f = fopen("/proc/cpuinfo", "r");
        from = "/proc/cpuinfo";
        while (f && fgets(line, sizeof line, f))
            if (!strncmp(line, "Features", 8) && strchr(line, ':')) { list = strchr(line, ':') + 1; break; }
        if (f) fclose(f);
    }
    // An x86 /proc/cpuinfo has no "Features" line; an AArch64 one without "sve" cannot be what is compared.
    char words[8192];
    snprintf(words, sizeof words, " %s ", list ? list : "");
    for (char *c = words; *c; c++) if (*c == '\n' || *c == '\t' || *c == ',') *c = ' ';
    if (!strstr(words, " sve ")) {
        snprintf(feature_report, sizeof feature_report, "sail_model: features as the model is configured (no chip SVE feature list)\n");
        return;
    }
    size_t n = (size_t)snprintf(feature_report, sizeof feature_report, "sail_model: features from %s, turned off:", from);
    for (size_t i = 0; i < sizeof chip_features / sizeof *chip_features; i++) {
        char want[32];
        snprintf(want, sizeof want, " %s ", chip_features[i].name);
        int has = strstr(words, want) != NULL;
        zFeatureImpl.data[znum_of_Feature(chip_features[i].feature)] = has;
        if (!has && n < sizeof feature_report) n += (size_t)snprintf(feature_report + n, sizeof feature_report - n, " %s", chip_features[i].name);
    }
    if (n < sizeof feature_report) snprintf(feature_report + n, sizeof feature_report - n, "\n");
}

static void start(void) {
    static int started;
    if (started) return;
    started = 1;
    model_init();
    mpz_init(num);
    mpz_init_set_ui(width, 0);
    CREATE(lbits)(&vec);
    mpz_set_ui(num, 2);   // 2 * 64 = 128 bits
    z__SetConfig("SVE.ScalableVectorExtension.veclen", num);
    mpz_set_ui(num, 1);
    z__SetConfig("cpu.has_arm_v9-0", num);   // Armv9.0-A with SVE2, the level of a Neoverse-N2
    z__InitSystem(UNIT);
    use_chip_features();   // after reset, which fills the model's feature table
    report_pid = getpid();
    atexit(report_features);   // at the end, where the fuzz job's tail of this log keeps it
    zCPTR_EL3.zbits = (zCPTR_EL3.zbits | (1u << 8)) & ~(uint64_t)(1u << 10);   // EZ=1, TFP=0
    zZCR_EL3.zbits = 0;                                                        // LEN=0: 128 bits
    reset_state = zPSTATE;
    have_exception = false;
}

int model_vl_bytes(void) {
    start();
    return (int)(zCurrentVL_read(UNIT) / 8);
}

// `n` bytes of `src`, little endian, as a model bit vector.
static void load_vec(const void *src, size_t n) {
    vec.len = n * 8;
    mpz_import(*vec.bits, n, -1, 1, 0, 0, src);
}
static void store_vec(void *dst, size_t n) {
    if (vec.len != n * 8) { fprintf(stderr, "sail_model: read %lu bits, expected %zu\n", (unsigned long)vec.len, n * 8); exit(1); }
    memset(dst, 0, n);
    mpz_export(dst, NULL, -1, 1, 0, 0, *vec.bits);
}

static const char *step_here(uint32_t w, const uint64_t *x, uint64_t nzcv, const uint64_t *v, const uint16_t *p,
               uint64_t *ox, uint64_t *onzcv, uint64_t *ofpsr, uint64_t *ov, uint16_t *op) {
    start();
    zPSTATE = reset_state;
    zPSTATE.zN = (nzcv >> 31) & 1;
    zPSTATE.zZ = (nzcv >> 30) & 1;
    zPSTATE.zC = (nzcv >> 29) & 1;
    zPSTATE.zV = (nzcv >> 28) & 1;
    zFPCR.zbits = 0;
    zFPSR.zbits = 0;
    zESR_EL3.zbits = ~(uint64_t)0;
    for (int i = 0; i < 31; i++) {
        mpz_set_ui(num, i);
        zX_set(num, 64, (sbits){ .len = 64, .bits = x[i] });
    }
    for (int i = 0; i < 32; i++) {
        mpz_set_ui(num, i);
        mpz_set_ui(width, 128);
        load_vec(&v[2 * i], 16);
        zZ_set(num, width, vec);
    }
    for (int i = 0; i < 16; i++) {
        mpz_set_ui(num, i);
        mpz_set_ui(width, 16);
        load_vec(&p[i], 2);
        zP_set(num, width, vec);
    }
    mpz_set_si(zSEE, -1);   // the decoder's redirect marker; the model resets it per instruction, ExecuteA64 does not
    zExecuteA64(w);
    if (have_exception) {
        have_exception = false;
        enum kind_zexception kind = current_exception->kind;
        if (kind == Kind_zError_Undefined || kind == Kind_zError_ReservedEncoding) return "undefined";
        if (kind == Kind_zError_ExceptionTaken) {
            if ((zESR_EL3.zbits >> 26) == 0) return "undefined";
            fprintf(stderr, "sail_model: %08x trapped, ESR_EL3 %llx\n", w, (unsigned long long)zESR_EL3.zbits);
            return "model-trap";
        }
        fprintf(stderr, "sail_model: %08x stopped at %s\n", w, *throw_location);
        return kind == Kind_zError_Unpredictable || kind == Kind_zError_ConstrainedUnpredictable ? "model-unpredictable" : "model-exception";
    }
    for (int i = 0; i < 31; i++) {
        mpz_set_ui(num, i);
        ox[i] = zX_read(num, 64).bits;
    }
    for (int i = 0; i < 32; i++) {
        mpz_set_ui(num, i);
        mpz_set_ui(width, 128);
        zZ_read(&vec, num, width);
        store_vec(&ov[2 * i], 16);
    }
    for (int i = 0; i < 16; i++) {
        mpz_set_ui(num, i);
        mpz_set_ui(width, 16);
        zP_read(&vec, num, width);
        store_vec(&op[i], 2);
    }
    *onzcv = (uint64_t)((zPSTATE.zN << 3) | (zPSTATE.zZ << 2) | (zPSTATE.zC << 1) | zPSTATE.zV) << 28;
    *ofpsr = zFPSR.zbits;
    return NULL;
}

// The model ends the process on a failed Sail assertion, so every word runs in a forked copy of it.
const char *model_step(uint32_t w, const uint64_t *x, uint64_t nzcv, const uint64_t *v, const uint16_t *p,
                       uint64_t *ox, uint64_t *onzcv, uint64_t *ofpsr, uint64_t *ov, uint16_t *op) {
    static const char *const why[] = {NULL, "undefined", "model-trap", "model-unpredictable", "model-exception"};
    static struct { int why; uint64_t x[31], nzcv, fpsr, v[64]; uint16_t p[16]; } r;
    int fd[2];
    start();
    fflush(stdout);   // or a child that exits writes the parent's buffered lines a second time
    if (pipe(fd)) { perror("pipe"); exit(1); }
    pid_t pid = fork();
    if (pid < 0) { perror("fork"); exit(1); }
    if (!pid) {
        const char *s = step_here(w, x, nzcv, v, p, r.x, &r.nzcv, &r.fpsr, r.v, r.p);
        for (r.why = 0; s && r.why < 4 && (!why[r.why] || strcmp(s, why[r.why])); r.why++) {}
        _exit(write(fd[1], &r, sizeof r) == (ssize_t)sizeof r ? 0 : 1);
    }
    close(fd[1]);
    size_t got = 0;
    ssize_t n;
    while (got < sizeof r && (n = read(fd[0], (char *)&r + got, sizeof r - got)) > 0) got += (size_t)n;
    close(fd[0]);
    waitpid(pid, NULL, 0);
    if (got != sizeof r) { fprintf(stderr, "sail_model: %08x ended the model (message above)\n", w); return "model-assert"; }
    if (r.why) return why[r.why];
    memcpy(ox, r.x, sizeof r.x);
    memcpy(ov, r.v, sizeof r.v);
    memcpy(op, r.p, sizeof r.p);
    *onzcv = r.nzcv;
    *ofpsr = r.fpsr;
    return NULL;
}
