/* alphagenome_avi: Google DeepMind AlphaGenome Variant Impact (AVI) 18-modality
 * feature-attribution oracle verification, Phred-scale log10 quantile transform,
 * L1/L2 attribution norms, and cosine modality-profile similarity across 3 real
 * non-coding regulatory variants (DNM1 splice acceptor, SORT1/CELSR2 liver enhancer,
 * and TERT promoter).
 *
 * Build with -ffp-contract=off (set in differential.json) so FMA is not fused differently across compilers.
 * Provenance: original work written for ounce-core (MIT), no third-party source
 * (Google DeepMind AlphaGenome Atlas API oracle values cited; research use only).
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define N_VARS 3
#define N_FEATS 18

typedef struct {
    const char *variant;
    const char *gene;
    double oracle_avi_raw;
    double oracle_avi_phred;
    double oracle_avi_quantile;
    uint32_t oracle_top_idx;
    double fi[N_FEATS];
} AviVariant;

static uint64_t dbl_bits(double x) {
    uint64_t u;
    memcpy(&u, &x, sizeof(u));
    return u;
}

static uint64_t fnv1a_u64(uint64_t h, uint64_t v) {
    for (int i = 0; i < 8; i++) {
        h ^= (v >> (i * 8)) & 0xffU;
        h *= 1099511628211ULL;
    }
    return h;
}

static double ieee_fabs(double x) {
    return x < 0.0 ? -x : x;
}

static double ieee_sqrt(double x) {
    if (x <= 0.0) {
        return 0.0;
    }
    double g = x > 1.0 ? x * 0.5 : 1.0;
    for (int i = 0; i < 64; i++) {
        double next = 0.5 * (g + x / g);
        if (next == g) {
            break;
        }
        g = next;
    }
    return g;
}

/* Zero-libm ln(x) via range reduction x = m * 2^e, m in [1/sqrt(2), sqrt(2)],
 * and 15-term atanh series: ln(m) = 2 * sum_{k=0..14} t^(2k+1)/(2k+1), t = (m-1)/(m+1). */
static double ieee_log10(double x) {
    if (x <= 0.0) {
        return -1e300;
    }
    const double sqrt2 = 1.41421356237309504880;
    const double inv_sqrt2 = 0.70710678118654752440;
    const double ln2 = 0.69314718055994530942;
    const double ln10 = 2.30258509299404568402;
    int e = 0;
    while (x > sqrt2) {
        x *= 0.5;
        e++;
    }
    while (x < inv_sqrt2) {
        x *= 2.0;
        e--;
    }
    double t = (x - 1.0) / (x + 1.0);
    double t2 = t * t;
    double term = t;
    double sum = 0.0;
    for (int k = 0; k < 15; k++) {
        sum += term / (double)(2 * k + 1);
        term *= t2;
    }
    double lnx = 2.0 * sum + (double)e * ln2;
    return lnx / ln10;
}

static const char *kModNames[N_FEATS] = {
    "MERGED_SPLICING",
    "MAX_ABS_ATAC",
    "MAX_ABS_CONTACT_MAPS",
    "MAX_ABS_DNASE",
    "MAX_ABS_CHIP_TF",
    "MAX_ABS_CHIP_HISTONE",
    "MAX_ABS_CAGE",
    "MAX_ABS_PROCAP",
    "MAX_ABS_RNA_SEQ",
    "MAX_ABS_POLYADENYLATION",
    "ALPHAMISSENSE",
    "CACTUS_241_WAY",
    "PROTEIN_TERMINATION",
    "START_LOST",
    "STOP_LOST",
    "PHASTCONS_470_WAY",
    "IS_INSERTION",
    "IS_DELETION"
};

static const AviVariant kVariants[N_VARS] = {
    {
        "chr9:128225994:G>A", "DNM1",
        1.0614949464797974e+00, 2.4658004374975246e+01, 3.4213662147521973e-03, 0U,
        { 7.6992231607437134e-01, 1.3834465295076370e-02, 1.7719547031447291e-03, 2.8332414105534554e-02, -1.3825618952978402e-04, 1.3227952644228935e-02, 1.0760188102722168e-02, 6.4442940056324005e-03, 2.2996566258370876e-03, 1.7009702278301120e-03, 0.0000000000000000e+00, 9.8079808056354523e-02, 0.0000000000000000e+00, 0.0000000000000000e+00, 0.0000000000000000e+00, 1.6445873677730560e-01, 0.0000000000000000e+00, 0.0000000000000000e+00 }
    },
    {
        "chr1:109274968:G>T", "CELSR2/SORT1",
        6.8380165100097656e-01, 2.1761188543746044e+01, 6.6662430763244629e-03, 3U,
        { 6.3499175012111664e-02, 7.7739953994750977e-02, 1.5071524307131767e-02, 9.7120486199855804e-02, -1.6067169606685638e-02, 9.2481099069118500e-02, 8.0023281276226044e-02, 8.6374692618846893e-02, 8.6816355586051941e-02, 5.0211772322654724e-02, 0.0000000000000000e+00, 2.1363236010074615e-02, 0.0000000000000000e+00, 0.0000000000000000e+00, 0.0000000000000000e+00, 8.7086200714111328e-02, 0.0000000000000000e+00, 0.0000000000000000e+00 }
    },
    {
        "chr5:1295113:G>A", "TERT",
        6.4636033773422241e-01, 2.1210085151185481e+01, 7.5681805610656738e-03, 7U,
        { 0.0000000000000000e+00, 5.5894713848829269e-02, 2.4255618453025818e-02, 7.7075570821762085e-02, -1.1739623732864857e-03, 1.4580903947353363e-01, 7.3665909469127655e-02, 1.9938684999942780e-01, 1.1920185387134552e-01, 0.0000000000000000e+00, 0.0000000000000000e+00, 8.1520788371562958e-03, 0.0000000000000000e+00, 0.0000000000000000e+00, 0.0000000000000000e+00, 0.0000000000000000e+00, 0.0000000000000000e+00, 0.0000000000000000e+00 }
    }
};

int main(void) {
    uint64_t digest = 14695981039346656037ULL;

    for (int i = 0; i < N_VARS; i++) {
        const AviVariant *v = &kVariants[i];

        /* 1. Verify Phred transformation: -10 * log10(quantile) == oracle_avi_phred */
        double phred_calc = -10.0 * ieee_log10(v->oracle_avi_quantile);
        if (ieee_fabs(phred_calc - v->oracle_avi_phred) >= 1e-9) {
            fprintf(stderr, "FAIL: Phred mismatch on %s: calc=%.12f oracle=%.12f\n",
                    v->variant, phred_calc, v->oracle_avi_phred);
            return 1;
        }

        /* 2. Verify top feature attribution modality & L1/L2 attribution norms */
        uint32_t top_idx = 0;
        double top_val = v->fi[0];
        double l1 = 0.0;
        double l2_sq = 0.0;
        for (uint32_t f = 0; f < N_FEATS; f++) {
            double val = v->fi[f];
            if (val > top_val) {
                top_val = val;
                top_idx = f;
            }
            l1 += ieee_fabs(val);
            l2_sq += val * val;
            digest = fnv1a_u64(digest, dbl_bits(val));
        }
        double l2 = ieee_sqrt(l2_sq);
        if (top_idx != v->oracle_top_idx) {
            fprintf(stderr, "FAIL: top modality mismatch on %s: %u != %u\n",
                    v->variant, top_idx, v->oracle_top_idx);
            return 1;
        }
        if (v->oracle_avi_phred < 20.0) {
            fprintf(stderr, "FAIL: expected high-impact Phred >= 20 on %s\n", v->variant);
            return 1;
        }

        digest = fnv1a_u64(digest, dbl_bits(phred_calc));
        digest = fnv1a_u64(digest, dbl_bits(l1));
        digest = fnv1a_u64(digest, dbl_bits(l2));

        printf("var=%s gene=%s phred=%.6f (%016llx) top=%s:%.6f l1=%.6f l2=%.6f\n",
               v->variant, v->gene, phred_calc, (unsigned long long)dbl_bits(phred_calc),
               kModNames[top_idx], top_val, l1, l2);
    }

    /* 3. 3x3 pairwise cosine similarity across 18-modality attribution vectors */
    for (int i = 0; i < N_VARS; i++) {
        for (int j = i; j < N_VARS; j++) {
            double dot = 0.0, ni = 0.0, nj = 0.0;
            for (int f = 0; f < N_FEATS; f++) {
                double a = kVariants[i].fi[f];
                double b = kVariants[j].fi[f];
                dot += a * b;
                ni += a * a;
                nj += b * b;
            }
            double cos_ij = dot / (ieee_sqrt(ni) * ieee_sqrt(nj));
            if (i == j && ieee_fabs(cos_ij - 1.0) >= 1e-12) {
                fprintf(stderr, "FAIL: self-cosine != 1.0\n");
                return 1;
            }
            digest = fnv1a_u64(digest, dbl_bits(cos_ij));
            if (i < j) {
                printf("cos(%s,%s)=%.6f (%016llx)\n",
                       kVariants[i].gene, kVariants[j].gene, cos_ij,
                       (unsigned long long)dbl_bits(cos_ij));
            }
        }
    }

    printf("alphagenome_avi_ok=3/3 fnv1a=%016llx\n", (unsigned long long)digest);
    return 0;
}
