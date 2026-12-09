// Freestanding verification of GraphCast (Lam et al., Science 2023):
// Geodesic icosahedral multi-mesh (M0 -> M1 subdivision on S^2), 3D edge geometry,
// LayerNorm, and SiLU message-passing over 42 nodes and 240 directed edges.
#include "../common/ounce_paper.h"
#ifdef HOST
#include <string.h>
#endif

static u64 splitmix64(u64 *s) {
    u64 z = (*s += 0x9e3779b97f4a7c15ULL);
    z = (z ^ (z >> 30)) * 0xbf58476d1ce4e5b9ULL;
    z = (z ^ (z >> 27)) * 0x94d049bb133111ebULL;
    return z ^ (z >> 31);
}

static u64 dbl_bits(double x) {
    u64 u;
    memcpy(&u, &x, 8);
    return u;
}

static void fnv_u64(u64 *h, u64 v) {
    for (int i = 0; i < 8; i++) {
        *h ^= (v >> (8 * i)) & 0xffULL;
        *h *= 0x100000001b3ULL;
    }
}

static double dabs(double x) { return x < 0.0 ? -x : x; }

// Deterministic freestanding exp(x) for |x| <= 20 via range reduction + Horner
static double paper_exp(double x) {
    if (x < -20.0) return 0.0;
    if (x > 20.0) x = 20.0;
    const double ln2 = 0.69314718055994530942;
    int k = (int)(x >= 0.0 ? (x / ln2 + 0.5) : (x / ln2 - 0.5));
    double r = x - (double)k * ln2;
    double p = 1.0 + r * (1.0 + r * (0.5 + r * (1.0/6.0 + r * (1.0/24.0 + r * (1.0/120.0 + r * (1.0/720.0 + r * (1.0/5040.0)))))));
    if (k > 0) { for (int i = 0; i < k; i++) p *= 2.0; }
    else if (k < 0) { for (int i = 0; i < -k; i++) p *= 0.5; }
    return p;
}

static double silu(double x) {
    return x / (1.0 + paper_exp(-x));
}

typedef struct { double x, y, z; } Vec3;

static Vec3 v3_norm(Vec3 a) {
    double l = paper_sqrt(a.x * a.x + a.y * a.y + a.z * a.z);
    Vec3 r = { a.x / l, a.y / l, a.z / l };
    return r;
}

#define MAX_V 42
#define MAX_F 80
#define MAX_E 240

typedef struct { int a, b, c; } Tri;
typedef struct { int u, v; } Edge;

static int find_or_add_mid(Vec3 verts[MAX_V], int *nv, int mid_map[MAX_V][MAX_V], int u, int v) {
    int a = u < v ? u : v, b = u < v ? v : u;
    if (mid_map[a][b] >= 0) return mid_map[a][b];
    Vec3 m = { 0.5 * (verts[a].x + verts[b].x), 0.5 * (verts[a].y + verts[b].y), 0.5 * verts[a].z + 0.5 * verts[b].z };
    int idx = (*nv)++;
    verts[idx] = v3_norm(m);
    mid_map[a][b] = idx;
    return idx;
}

int paper_main(void) {
    u64 digest = 0xcbf29ce484222325ULL;
    const double phi = 0.5 * (1.0 + paper_sqrt(5.0));

    Vec3 raw12[12] = {
        {-1,  phi, 0}, { 1,  phi, 0}, {-1, -phi, 0}, { 1, -phi, 0},
        { 0, -1,  phi}, { 0,  1,  phi}, { 0, -1, -phi}, { 0,  1, -phi},
        { phi, 0, -1}, { phi, 0,  1}, {-phi, 0, -1}, {-phi, 0,  1}
    };
    const Tri faces0[20] = {
        {0,11,5},{0,5,1},{0,1,7},{0,7,10},{0,10,11},
        {1,5,9},{5,11,4},{11,10,2},{10,7,6},{7,1,8},
        {3,9,4},{3,4,2},{3,2,6},{3,6,8},{3,8,9},
        {4,9,5},{2,4,11},{6,2,10},{8,6,7},{9,8,1}
    };

    Vec3 verts[MAX_V];
    int nv = 12;
    for (int i = 0; i < 12; i++) verts[i] = v3_norm(raw12[i]);

    // Check M0 unit-sphere norms and constant edge chord length 2 / sqrt(1 + phi^2)
    double expected_len0 = 2.0 / paper_sqrt(1.0 + phi * phi);
    for (int f = 0; f < 20; f++) {
        int idx[3] = { faces0[f].a, faces0[f].b, faces0[f].c };
        for (int k = 0; k < 3; k++) {
            Vec3 p = verts[idx[k]], q = verts[idx[(k + 1) % 3]];
            double len = paper_sqrt((p.x-q.x)*(p.x-q.x) + (p.y-q.y)*(p.y-q.y) + (p.z-q.z)*(p.z-q.z));
            if (dabs(len - expected_len0) > 1e-12) return 1;
        }
    }

    // Subdivide M0 -> M1 (42 vertices, 80 faces, 120 undirected / 240 directed edges)
    int mid_map[MAX_V][MAX_V];
    for (int i = 0; i < MAX_V; i++) for (int j = 0; j < MAX_V; j++) mid_map[i][j] = -1;
    Tri faces1[MAX_F];
    int nf = 0;
    for (int f = 0; f < 20; f++) {
        int v0 = faces0[f].a, v1 = faces0[f].b, v2 = faces0[f].c;
        int m01 = find_or_add_mid(verts, &nv, mid_map, v0, v1);
        int m12 = find_or_add_mid(verts, &nv, mid_map, v1, v2);
        int m20 = find_or_add_mid(verts, &nv, mid_map, v2, v0);
        faces1[nf++] = (Tri){v0, m01, m20};
        faces1[nf++] = (Tri){v1, m12, m01};
        faces1[nf++] = (Tri){v2, m20, m12};
        faces1[nf++] = (Tri){m01, m12, m20};
    }
    if (nv != 42 || nf != 80) return 2;

    Edge edges[MAX_E];
    int ne = 0;
    u8 adj[MAX_V][MAX_V];
    memset(adj, 0, sizeof(adj));
    for (int f = 0; f < nf; f++) {
        int tri[3] = { faces1[f].a, faces1[f].b, faces1[f].c };
        for (int k = 0; k < 3; k++) {
            int u = tri[k], v = tri[(k + 1) % 3];
            if (!adj[u][v]) { adj[u][v] = 1; edges[ne++] = (Edge){u, v}; }
            if (!adj[v][u]) { adj[v][u] = 1; edges[ne++] = (Edge){v, u}; }
        }
    }
    if (ne != 240) return 3;

    // Initialize node latent features h[42][4] deterministically
    double h[MAX_V][4], msg_sum[MAX_V][4];
    u64 rng = 0x202311146ca57003ULL;
    for (int i = 0; i < nv; i++) {
        for (int c = 0; c < 4; c++) {
            h[i][c] = ((double)(splitmix64(&rng) & 0xffffULL) / 32768.0) - 1.0;
        }
    }

    // 2 rounds of GraphCast-style edge message passing + LayerNorm + residual
    for (int step = 0; step < 2; step++) {
        memset(msg_sum, 0, sizeof(msg_sum));
        for (int e = 0; e < ne; e++) {
            int u = edges[e].u, v = edges[e].v;
            Vec3 duv = { verts[v].x - verts[u].x, verts[v].y - verts[u].y, verts[v].z - verts[u].z };
            double elen = paper_sqrt(duv.x * duv.x + duv.y * duv.y + duv.z * duv.z);
            double geom[4] = { duv.x, duv.y, duv.z, elen };
            for (int c = 0; c < 4; c++) {
                double m = silu(0.5 * h[u][c] + 0.5 * h[v][c] + 0.25 * geom[c]);
                msg_sum[v][c] += m;
            }
        }
        for (int i = 0; i < nv; i++) {
            double upd[4], mean = 0.0, var = 0.0;
            for (int c = 0; c < 4; c++) {
                upd[c] = h[i][c] + 0.1 * msg_sum[i][c];
                mean += upd[c];
            }
            mean *= 0.25;
            for (int c = 0; c < 4; c++) {
                double d = upd[c] - mean;
                var += d * d;
            }
            double inv_std = 1.0 / paper_sqrt(var * 0.25 + 1e-5);
            for (int c = 0; c < 4; c++) {
                h[i][c] = (upd[c] - mean) * inv_std;
                fnv_u64(&digest, dbl_bits(h[i][c]));
            }
        }
    }

    pstr("PASS graphcast-m0-chord: ok\n");
    pstr("PASS graphcast-m1-mesh: v="); pdec(nv); pstr(" f="); pdec(nf); pstr(" e="); pdec(ne); pstr("\n");
    pstr("PASS graphcast-digest: "); phex(digest, 16); pstr("\n");
    return 0;
}
