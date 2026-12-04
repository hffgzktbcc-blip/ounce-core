/* chem_rdkit: Molecular graph verification, Morgan/WL 256-bit fingerprints,
 * Tanimoto similarity matrix, and 3D Lennard-Jones + screened Coulomb force-field
 * energy across 8 PubChem-resolved drug molecules with RDKit ETKDGv3 3D coordinates.
 *
 * Build with -ffp-contract=off (set in differential.json) so FMA is not fused differently across compilers.
 * Provenance: original work written for ounce-core (MIT), no third-party source
 * (PubChem PUG REST CIDs and RDKit ETKDGv3 / descriptor oracle data cited).
 */

#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define NUM_MOLS 8
#define MAX_ATOMS 17
#define MAX_BONDS 18

typedef struct {
    uint8_t z;
    uint8_t h_count;
    uint8_t aromatic;
    double x;
    double y;
    double zc;
} AtomSpec;

typedef struct {
    uint8_t u;
    uint8_t v;
    uint8_t order_x2;
} BondSpec;

typedef struct {
    const char *name;
    uint32_t cid;
    double oracle_mw;
    uint32_t oracle_heavy;
    uint32_t oracle_rings;
    uint32_t n_atoms;
    uint32_t n_bonds;
    AtomSpec atoms[MAX_ATOMS];
    BondSpec bonds[MAX_BONDS];
} MolSpec;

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
    for (int i = 0; i < 60; i++) {
        double next = 0.5 * (g + x / g);
        if (next == g) {
            break;
        }
        g = next;
    }
    return g;
}

static uint64_t splitmix64(uint64_t x) {
    x += 0x9e3779b97f4a7c15ULL;
    x = (x ^ (x >> 30)) * 0xbf58476d1ce4e5b9ULL;
    x = (x ^ (x >> 27)) * 0x94d049bb133111ebULL;
    return x ^ (x >> 31);
}

static uint32_t popcount64(uint64_t x) {
    x = x - ((x >> 1) & 0x5555555555555555ULL);
    x = (x & 0x3333333333333333ULL) + ((x >> 2) & 0x3333333333333333ULL);
    x = (x + (x >> 4)) & 0x0f0f0f0f0f0f0f0fULL;
    return (uint32_t)((x * 0x0101010101010101ULL) >> 56);
}

static double atomic_weight(uint8_t z) {
    switch (z) {
        case 1: return 1.008;
        case 6: return 12.011;
        case 7: return 14.007;
        case 8: return 15.999;
        default: return 0.0;
    }
}

static void lj_coul_params(uint8_t z, uint8_t aromatic, uint8_t h_count,
                           double *sigma, double *eps, double *q) {
    if (z == 6) {
        *sigma = 3.40;
        *eps = 0.1094;
        *q = aromatic ? 0.05 : (h_count == 0 ? 0.15 : 0.03);
    } else if (z == 7) {
        *sigma = 3.25;
        *eps = 0.1700;
        *q = aromatic ? -0.30 : -0.35;
    } else if (z == 8) {
        *sigma = 3.12;
        *eps = 0.2100;
        *q = h_count > 0 ? -0.42 : -0.40;
    } else {
        *sigma = 3.00;
        *eps = 0.1000;
        *q = 0.0;
    }
}

static const MolSpec kMols[NUM_MOLS] = {
    {
        "aspirin", 2244U, 180.159000, 13U, 1U,
        13U, 13U,
        {
            { 6U, 3U, 0U, -2.790822196195, -2.286320052468, 0.077568753498 },
            { 6U, 0U, 0U, -1.819504017404, -1.198563224524, -0.298892534059 },
            { 8U, 0U, 0U, -1.714563441782, -0.901866558958, -1.534782097720 },
            { 8U, 0U, 0U, -1.072465109911, -0.551155532054, 0.673552575662 },
            { 6U, 0U, 1U, -0.165315564821, 0.455881906575, 0.381014824909 },
            { 6U, 1U, 1U, -0.653551924695, 1.748040996712, 0.376421069389 },
            { 6U, 1U, 1U, 0.145026359579, 2.843739896175, 0.100413895969 },
            { 6U, 1U, 1U, 1.481103886983, 2.569614683555, -0.175193420670 },
            { 6U, 1U, 1U, 1.984884064808, 1.285533485065, -0.174800764545 },
            { 6U, 0U, 1U, 1.165923630781, 0.209465405645, 0.104046000001 },
            { 6U, 0U, 0U, 1.699320150294, -1.159236938442, 0.105259158507 },
            { 8U, 0U, 0U, 0.984246025759, -2.163863343221, 0.354456316238 },
            { 8U, 1U, 0U, 3.035645044098, -1.326114690369, -0.179858317493 },
        },
        {
            { 0U, 1U, 2U },
            { 1U, 2U, 4U },
            { 1U, 3U, 2U },
            { 3U, 4U, 2U },
            { 4U, 5U, 3U },
            { 5U, 6U, 3U },
            { 6U, 7U, 3U },
            { 7U, 8U, 3U },
            { 8U, 9U, 3U },
            { 9U, 10U, 2U },
            { 10U, 11U, 4U },
            { 10U, 12U, 2U },
            { 9U, 4U, 3U },
        }
    },
    {
        "caffeine", 2519U, 194.194000, 14U, 2U,
        14U, 15U,
        {
            { 6U, 3U, 0U, -2.589873282539, -2.040806189382, -0.079545540248 },
            { 7U, 0U, 1U, -2.014005924077, -0.722138934868, -0.137329929741 },
            { 6U, 1U, 1U, -2.751055530524, 0.402376817768, -0.216899190118 },
            { 7U, 0U, 1U, -1.870052742746, 1.431167025265, -0.251330863161 },
            { 6U, 0U, 1U, -0.605259412086, 0.962760139875, -0.194563986205 },
            { 6U, 0U, 1U, -0.705028791547, -0.413554116405, -0.121888348745 },
            { 6U, 0U, 1U, 0.471656067571, -1.146659882457, -0.052834747713 },
            { 8U, 0U, 0U, 0.394351657972, -2.386337923998, 0.012945066064 },
            { 7U, 0U, 1U, 1.684805272746, -0.550249796165, -0.055465498328 },
            { 6U, 0U, 1U, 1.726276432978, 0.808864076981, -0.128641673992 },
            { 8U, 0U, 0U, 2.819967902106, 1.429734593488, -0.135553341419 },
            { 7U, 0U, 1U, 0.608623327577, 1.545233130745, -0.196417485340 },
            { 6U, 3U, 0U, 0.653699121706, 3.012461116757, -0.275418362120 },
            { 6U, 3U, 0U, 2.917248838624, -1.301425857659, 0.015929833082 },
        },
        {
            { 0U, 1U, 2U },
            { 1U, 2U, 3U },
            { 2U, 3U, 3U },
            { 3U, 4U, 3U },
            { 4U, 5U, 3U },
            { 5U, 6U, 3U },
            { 6U, 7U, 4U },
            { 6U, 8U, 3U },
            { 8U, 9U, 3U },
            { 9U, 10U, 4U },
            { 9U, 11U, 3U },
            { 11U, 12U, 2U },
            { 8U, 13U, 2U },
            { 5U, 1U, 3U },
            { 11U, 4U, 3U },
        }
    },
    {
        "ibuprofen", 3672U, 206.285000, 15U, 1U,
        15U, 15U,
        {
            { 6U, 3U, 0U, 2.813122585507, 1.592724287759, 0.164687116967 },
            { 6U, 1U, 0U, 3.088142731155, 0.165030768244, -0.186421562172 },
            { 6U, 3U, 0U, 4.557883135035, -0.140392301892, 0.003564469364 },
            { 6U, 2U, 0U, 2.313816996307, -0.838501096460, 0.615566122191 },
            { 6U, 0U, 1U, 0.838454444276, -0.689287487834, 0.468130478421 },
            { 6U, 1U, 1U, 0.089648108992, 0.127216771328, 1.308265957175 },
            { 6U, 1U, 1U, -1.271040021373, 0.194019800816, 1.084813919270 },
            { 6U, 0U, 1U, -1.892208102069, -0.521711630807, 0.061098153441 },
            { 6U, 1U, 1U, -1.124564278388, -1.336569086078, -0.772764857820 },
            { 6U, 1U, 1U, 0.248719771413, -1.407964839662, -0.552155486366 },
            { 6U, 1U, 0U, -3.355930250825, -0.401594794291, -0.119689092109 },
            { 6U, 3U, 0U, -4.172897208467, -0.742953092809, 1.083966453632 },
            { 6U, 0U, 0U, -3.609619466881, 1.021998784845, -0.511025207483 },
            { 8U, 0U, 0U, -4.162056201222, 1.190656210135, -1.631788207182 },
            { 8U, 1U, 0U, -3.253975777530, 2.080494823646, 0.317420344187 },
        },
        {
            { 0U, 1U, 2U },
            { 1U, 2U, 2U },
            { 1U, 3U, 2U },
            { 3U, 4U, 2U },
            { 4U, 5U, 3U },
            { 5U, 6U, 3U },
            { 6U, 7U, 3U },
            { 7U, 8U, 3U },
            { 8U, 9U, 3U },
            { 7U, 10U, 2U },
            { 10U, 11U, 2U },
            { 10U, 12U, 2U },
            { 12U, 13U, 4U },
            { 12U, 14U, 2U },
            { 9U, 4U, 3U },
        }
    },
    {
        "acetaminophen", 1983U, 151.165000, 11U, 1U,
        11U, 11U,
        {
            { 6U, 3U, 0U, 3.751098673441, -0.141197555716, 0.719858098304 },
            { 6U, 0U, 0U, 2.342055734725, 0.367373247756, 0.682063908984 },
            { 8U, 0U, 0U, 2.131157899647, 1.527971236369, 1.016933971922 },
            { 7U, 1U, 0U, 1.321895771487, -0.498454740120, 0.267227480835 },
            { 6U, 0U, 1U, -0.051379350404, -0.206098691691, 0.166531396761 },
            { 6U, 1U, 1U, -0.886648413834, -1.217271336977, -0.267889959220 },
            { 6U, 1U, 1U, -2.266366923421, -1.030615004075, -0.402684704459 },
            { 6U, 0U, 1U, -2.860878947532, 0.179883061329, -0.106095148651 },
            { 6U, 1U, 1U, -2.026107570431, 1.189700348976, 0.327835607118 },
            { 6U, 1U, 1U, -0.643720702109, 0.997577036954, 0.461286093639 },
            { 8U, 1U, 0U, -4.225612663231, 0.409251176609, -0.225378516501 },
        },
        {
            { 0U, 1U, 2U },
            { 1U, 2U, 4U },
            { 1U, 3U, 2U },
            { 3U, 4U, 2U },
            { 4U, 5U, 3U },
            { 5U, 6U, 3U },
            { 6U, 7U, 3U },
            { 7U, 8U, 3U },
            { 8U, 9U, 3U },
            { 7U, 10U, 2U },
            { 9U, 4U, 3U },
        }
    },
    {
        "naproxen", 156391U, 230.263000, 17U, 2U,
        17U, 18U,
        {
            { 6U, 3U, 0U, -3.401141818015, -0.053720133716, -1.923620521445 },
            { 6U, 1U, 0U, -3.318140443857, -0.136895504154, -0.404626424036 },
            { 6U, 0U, 1U, -1.864540674736, -0.431587756485, -0.137344930409 },
            { 6U, 1U, 1U, -0.885344340860, 0.529440976426, -0.361241163457 },
            { 6U, 0U, 1U, 0.447227217943, 0.232047881778, -0.106714703330 },
            { 6U, 0U, 1U, 0.787145891783, -1.018182264870, 0.367334735711 },
            { 6U, 1U, 1U, -0.174094733370, -1.984888107923, 0.595241718358 },
            { 6U, 1U, 1U, -1.502174456229, -1.693787743964, 0.343413860268 },
            { 6U, 1U, 1U, 2.134576271094, -1.284503095869, 0.612722200202 },
            { 6U, 0U, 1U, 3.090953643302, -0.327679789874, 0.387702966735 },
            { 6U, 1U, 1U, 2.773386402240, 0.934941860757, -0.088131725982 },
            { 6U, 1U, 1U, 1.422777089908, 1.201982312695, -0.334129457279 },
            { 8U, 0U, 0U, 4.409899444639, -0.678577195771, 0.659326801510 },
            { 6U, 3U, 0U, 5.405643289437, 0.301367844472, 0.430717564444 },
            { 6U, 0U, 0U, -3.806439562652, 1.074293939031, 0.258628211380 },
            { 8U, 0U, 0U, -4.265434726996, 2.010187019488, -0.480237668101 },
            { 8U, 1U, 0U, -3.800810292241, 1.266556421998, 1.637596652113 },
        },
        {
            { 0U, 1U, 2U },
            { 1U, 2U, 2U },
            { 2U, 3U, 3U },
            { 3U, 4U, 3U },
            { 4U, 5U, 3U },
            { 5U, 6U, 3U },
            { 6U, 7U, 3U },
            { 5U, 8U, 3U },
            { 8U, 9U, 3U },
            { 9U, 10U, 3U },
            { 10U, 11U, 3U },
            { 9U, 12U, 2U },
            { 12U, 13U, 2U },
            { 1U, 14U, 2U },
            { 14U, 15U, 4U },
            { 14U, 16U, 2U },
            { 7U, 2U, 3U },
            { 11U, 4U, 3U },
        }
    },
    {
        "metformin", 4091U, 129.167000, 9U, 0U,
        9U, 8U,
        {
            { 6U, 3U, 0U, -1.699984006843, 1.532262496366, 0.004888619089 },
            { 7U, 0U, 0U, -1.532632521052, 0.082411682726, 0.024358787905 },
            { 6U, 3U, 0U, -2.695226764989, -0.783707352823, 0.019491115969 },
            { 6U, 0U, 0U, -0.194684541225, -0.401435215456, 0.047644801040 },
            { 7U, 1U, 0U, 0.127311169633, -1.630276760645, 0.190280875353 },
            { 7U, 0U, 0U, 0.866653839455, 0.541039334960, -0.097288917429 },
            { 6U, 0U, 0U, 2.098185925804, 0.217460565686, -0.235470218313 },
            { 7U, 2U, 0U, 3.048551667033, 1.279313234252, -0.369843614606 },
            { 7U, 2U, 0U, 2.529082439479, -1.149569221198, -0.257264176286 },
        },
        {
            { 0U, 1U, 2U },
            { 1U, 2U, 2U },
            { 1U, 3U, 2U },
            { 3U, 4U, 4U },
            { 3U, 5U, 2U },
            { 5U, 6U, 4U },
            { 6U, 7U, 2U },
            { 6U, 8U, 2U },
        }
    },
    {
        "nicotine", 89594U, 162.236000, 12U, 2U,
        12U, 13U,
        {
            { 6U, 3U, 0U, -1.363802248350, 0.944435566823, -1.288440691280 },
            { 7U, 0U, 0U, -1.226317081027, 0.920635196669, 0.146690512166 },
            { 6U, 2U, 0U, -2.431486725019, 0.411828098278, 0.790188939238 },
            { 6U, 2U, 0U, -2.280880282843, -1.094651398503, 0.793219239823 },
            { 6U, 2U, 0U, -0.807467271115, -1.378878688729, 0.477266542021 },
            { 6U, 1U, 0U, -0.229235709075, -0.005953769294, 0.616529697627 },
            { 6U, 0U, 1U, 1.113343008563, 0.166199620745, 0.054754520435 },
            { 6U, 1U, 1U, 1.612845771421, 1.463759802969, -0.016345407877 },
            { 7U, 0U, 1U, 2.836442363870, 1.717421066794, -0.517522819410 },
            { 6U, 1U, 1U, 3.595030183549, 0.697868237490, -0.959808234338 },
            { 6U, 1U, 1U, 3.164167429825, -0.602019639274, -0.918672172148 },
            { 6U, 1U, 1U, 1.910438507328, -0.862808940067, -0.405250151619 },
        },
        {
            { 0U, 1U, 2U },
            { 1U, 2U, 2U },
            { 2U, 3U, 2U },
            { 3U, 4U, 2U },
            { 4U, 5U, 2U },
            { 5U, 6U, 2U },
            { 6U, 7U, 3U },
            { 7U, 8U, 3U },
            { 8U, 9U, 3U },
            { 9U, 10U, 3U },
            { 10U, 11U, 3U },
            { 5U, 1U, 2U },
            { 11U, 6U, 3U },
        }
    },
    {
        "dopamine", 681U, 153.181000, 11U, 1U,
        11U, 11U,
        {
            { 6U, 1U, 1U, -0.097320177042, -0.926025233845, -0.748468149488 },
            { 6U, 1U, 1U, -1.354571076498, -1.495594044150, -0.551898688404 },
            { 6U, 0U, 1U, -2.293757583714, -0.754148653632, 0.170082803592 },
            { 6U, 0U, 1U, -1.995815269680, 0.497694307372, 0.673972391228 },
            { 6U, 1U, 1U, -0.750467600734, 1.064172806465, 0.480400680061 },
            { 6U, 0U, 1U, 0.186606536065, 0.340516350030, -0.232012351877 },
            { 6U, 2U, 0U, 1.531675427240, 0.966654147188, -0.434037851323 },
            { 6U, 2U, 0U, 2.504838220592, 0.637968421563, 0.653802230516 },
            { 7U, 2U, 0U, 2.783957559440, -0.763830956557, 0.820389332014 },
            { 8U, 1U, 0U, -3.003658246984, 1.149321245068, 1.377750793571 },
            { 8U, 1U, 0U, -3.577804523961, -1.285531372690, 0.395643138303 },
        },
        {
            { 0U, 1U, 3U },
            { 1U, 2U, 3U },
            { 2U, 3U, 3U },
            { 3U, 4U, 3U },
            { 4U, 5U, 3U },
            { 5U, 6U, 2U },
            { 6U, 7U, 2U },
            { 7U, 8U, 2U },
            { 3U, 9U, 2U },
            { 2U, 10U, 2U },
            { 5U, 0U, 3U },
        }
    },
};

static void sort_u64(uint64_t *arr, uint32_t n) {
    for (uint32_t i = 1; i < n; i++) {
        uint64_t key = arr[i];
        uint32_t j = i;
        while (j > 0 && arr[j - 1] > key) {
            arr[j] = arr[j - 1];
            j--;
        }
        arr[j] = key;
    }
}

static uint32_t count_components(const MolSpec *m, const uint8_t adj[MAX_ATOMS][MAX_ATOMS]) {
    uint8_t vis[MAX_ATOMS];
    uint8_t queue[MAX_ATOMS];
    memset(vis, 0, sizeof(vis));
    uint32_t comps = 0;
    for (uint32_t s = 0; s < m->n_atoms; s++) {
        if (vis[s]) {
            continue;
        }
        comps++;
        uint32_t head = 0, tail = 0;
        queue[tail++] = (uint8_t)s;
        vis[s] = 1;
        while (head < tail) {
            uint8_t u = queue[head++];
            for (uint32_t v = 0; v < m->n_atoms; v++) {
                if (adj[u][v] && !vis[v]) {
                    vis[v] = 1;
                    queue[tail++] = (uint8_t)v;
                }
            }
        }
    }
    return comps;
}

int main(void) {
    uint64_t digest = 14695981039346656037ULL;
    uint64_t fps[NUM_MOLS][4];
    memset(fps, 0, sizeof(fps));

    for (uint32_t mi = 0; mi < NUM_MOLS; mi++) {
        const MolSpec *m = &kMols[mi];
        uint8_t adj[MAX_ATOMS][MAX_ATOMS];
        uint8_t deg[MAX_ATOMS];
        memset(adj, 0, sizeof(adj));
        memset(deg, 0, sizeof(deg));

        for (uint32_t bi = 0; bi < m->n_bonds; bi++) {
            uint8_t u = m->bonds[bi].u;
            uint8_t v = m->bonds[bi].v;
            uint8_t ox2 = m->bonds[bi].order_x2;
            adj[u][v] = ox2;
            adj[v][u] = ox2;
            deg[u]++;
            deg[v]++;
        }

        /* 1. Molecular Graph & RDKit Oracle Verification */
        uint32_t heavy = m->n_atoms;
        double mw = 0.0;
        for (uint32_t ai = 0; ai < m->n_atoms; ai++) {
            double aw = atomic_weight(m->atoms[ai].z);
            if (aw <= 0.0) {
                fprintf(stderr, "FAIL: unknown atomic number %u in %s\n", m->atoms[ai].z, m->name);
                return 1;
            }
            mw += aw + (double)m->atoms[ai].h_count * atomic_weight(1);
        }
        uint32_t comps = count_components(m, adj);
        uint32_t rings = m->n_bonds - m->n_atoms + comps;

        if (heavy != m->oracle_heavy) {
            fprintf(stderr, "FAIL: %s heavy=%u != oracle=%u\n", m->name, heavy, m->oracle_heavy);
            return 1;
        }
        if (rings != m->oracle_rings) {
            fprintf(stderr, "FAIL: %s rings=%u != oracle=%u\n", m->name, rings, m->oracle_rings);
            return 1;
        }
        if (ieee_fabs(mw - m->oracle_mw) >= 0.01) {
            fprintf(stderr, "FAIL: %s mw=%.4f != oracle=%.4f\n", m->name, mw, m->oracle_mw);
            return 1;
        }

        /* 2. Radius-2 WL/Morgan 256-bit Circular Fingerprint */
        uint64_t h_cur[MAX_ATOMS];
        uint64_t h_next[MAX_ATOMS];
        for (uint32_t ai = 0; ai < m->n_atoms; ai++) {
            uint64_t inv = ((uint64_t)m->atoms[ai].z << 24)
                         | ((uint64_t)deg[ai] << 16)
                         | ((uint64_t)m->atoms[ai].h_count << 8)
                         | (uint64_t)m->atoms[ai].aromatic;
            h_cur[ai] = splitmix64(inv);
            uint32_t bit = (uint32_t)(h_cur[ai] & 255ULL);
            fps[mi][bit >> 6] |= (1ULL << (bit & 63U));
        }

        for (uint32_t r = 1; r <= 2; r++) {
            for (uint32_t ai = 0; ai < m->n_atoms; ai++) {
                uint64_t nbrs[MAX_ATOMS];
                uint32_t nn = 0;
                for (uint32_t aj = 0; aj < m->n_atoms; aj++) {
                    if (adj[ai][aj]) {
                        nbrs[nn++] = splitmix64(h_cur[aj] ^ ((uint64_t)adj[ai][aj] << 56));
                    }
                }
                sort_u64(nbrs, nn);
                uint64_t acc = splitmix64(h_cur[ai] ^ ((uint64_t)r << 48));
                for (uint32_t k = 0; k < nn; k++) {
                    acc = splitmix64(acc ^ nbrs[k]);
                }
                h_next[ai] = acc;
                uint32_t bit = (uint32_t)(acc & 255ULL);
                fps[mi][bit >> 6] |= (1ULL << (bit & 63U));
            }
            for (uint32_t ai = 0; ai < m->n_atoms; ai++) {
                h_cur[ai] = h_next[ai];
            }
        }

        uint32_t fp_pop = 0;
        for (int w = 0; w < 4; w++) {
            fp_pop += popcount64(fps[mi][w]);
            digest = fnv1a_u64(digest, fps[mi][w]);
        }

        /* 3. 3D Non-Bonded Lennard-Jones 12-6 + Screened Coulomb + Mass-Weighted Rg */
        double e_lj = 0.0;
        double e_coul = 0.0;
        for (uint32_t i = 0; i < m->n_atoms; i++) {
            double sig_i, eps_i, q_i;
            lj_coul_params(m->atoms[i].z, m->atoms[i].aromatic, m->atoms[i].h_count, &sig_i, &eps_i, &q_i);
            for (uint32_t j = i + 1; j < m->n_atoms; j++) {
                if (adj[i][j]) {
                    continue;
                }
                double sig_j, eps_j, q_j;
                lj_coul_params(m->atoms[j].z, m->atoms[j].aromatic, m->atoms[j].h_count, &sig_j, &eps_j, &q_j);
                double dx = m->atoms[i].x - m->atoms[j].x;
                double dy = m->atoms[i].y - m->atoms[j].y;
                double dz = m->atoms[i].zc - m->atoms[j].zc;
                double r = ieee_sqrt(dx * dx + dy * dy + dz * dz);
                if (r < 0.5) {
                    r = 0.5;
                }
                double sig_ij = 0.5 * (sig_i + sig_j);
                double eps_ij = ieee_sqrt(eps_i * eps_j);
                double sr = sig_ij / r;
                double sr2 = sr * sr;
                double sr6 = sr2 * sr2 * sr2;
                double sr12 = sr6 * sr6;
                e_lj += 4.0 * eps_ij * (sr12 - sr6);
                e_coul += 332.0637 * (q_i * q_j) / (4.0 * r);
            }
        }

        double total_mass = 0.0;
        double cx = 0.0, cy = 0.0, cz = 0.0;
        for (uint32_t i = 0; i < m->n_atoms; i++) {
            double mass = atomic_weight(m->atoms[i].z);
            total_mass += mass;
            cx += mass * m->atoms[i].x;
            cy += mass * m->atoms[i].y;
            cz += mass * m->atoms[i].zc;
        }
        cx /= total_mass;
        cy /= total_mass;
        cz /= total_mass;
        double rg2 = 0.0;
        for (uint32_t i = 0; i < m->n_atoms; i++) {
            double mass = atomic_weight(m->atoms[i].z);
            double dx = m->atoms[i].x - cx;
            double dy = m->atoms[i].y - cy;
            double dz = m->atoms[i].zc - cz;
            rg2 += mass * (dx * dx + dy * dy + dz * dz);
        }
        double rg = ieee_sqrt(rg2 / total_mass);

        if (!(e_lj == e_lj && ieee_fabs(e_lj) < 1e9 &&
              e_coul == e_coul && ieee_fabs(e_coul) < 1e9 &&
              rg == rg && rg > 0.0 && rg < 1e3)) {
            fprintf(stderr, "FAIL: non-finite 3D energy/Rg for %s\n", m->name);
            return 1;
        }

        uint64_t lj_bits = dbl_bits(e_lj);
        uint64_t coul_bits = dbl_bits(e_coul);
        uint64_t rg_bits = dbl_bits(rg);
        digest = fnv1a_u64(digest, lj_bits);
        digest = fnv1a_u64(digest, coul_bits);
        digest = fnv1a_u64(digest, rg_bits);

        printf("mol=%s cid=%u heavy=%u rings=%u mw=%.3f fp_bits=%u rg=%.6f lj=%016llx coul=%016llx\n",
               m->name, m->cid, heavy, rings, mw, fp_pop, rg,
               (unsigned long long)lj_bits, (unsigned long long)coul_bits);
    }

    /* 4. 8x8 Pairwise Tanimoto Matrix */
    double tanimoto[NUM_MOLS][NUM_MOLS];
    double off_sum = 0.0;
    uint32_t off_cnt = 0;
    double max_pair_sim = -1.0;
    uint32_t max_i = 0, max_j = 1;

    for (uint32_t i = 0; i < NUM_MOLS; i++) {
        for (uint32_t j = 0; j < NUM_MOLS; j++) {
            uint32_t inter = 0, uni = 0;
            for (int w = 0; w < 4; w++) {
                inter += popcount64(fps[i][w] & fps[j][w]);
                uni += popcount64(fps[i][w] | fps[j][w]);
            }
            double sim = uni > 0 ? (double)inter / (double)uni : 0.0;
            tanimoto[i][j] = sim;
        }
    }

    for (uint32_t i = 0; i < NUM_MOLS; i++) {
        if (dbl_bits(tanimoto[i][i]) != 0x3ff0000000000000ULL) {
            fprintf(stderr, "FAIL: Tanimoto self-similarity != 1.0 for %s\n", kMols[i].name);
            return 1;
        }
        for (uint32_t j = 0; j < NUM_MOLS; j++) {
            if (dbl_bits(tanimoto[i][j]) != dbl_bits(tanimoto[j][i])) {
                fprintf(stderr, "FAIL: Tanimoto asymmetry (%u,%u)\n", i, j);
                return 1;
            }
            digest = fnv1a_u64(digest, dbl_bits(tanimoto[i][j]));
            if (i < j) {
                off_sum += tanimoto[i][j];
                off_cnt++;
                if (tanimoto[i][j] > max_pair_sim) {
                    max_pair_sim = tanimoto[i][j];
                    max_i = i;
                    max_j = j;
                }
            }
        }
    }

    printf("tanimoto_mean=%.6f tanimoto_max_pair=%s-%s:%.6f\n",
           off_sum / (double)off_cnt, kMols[max_i].name, kMols[max_j].name, max_pair_sim);
    printf("chem_rdkit_ok=8/8 fnv1a=%016llx\n", (unsigned long long)digest);
    return 0;
}
