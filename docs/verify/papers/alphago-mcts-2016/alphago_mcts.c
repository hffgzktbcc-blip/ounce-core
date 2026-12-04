// Freestanding verification of AlphaGo (Silver et al., Nature 2016):
// PUCT MCTS selection, backup, Zobrist hashing, and Go capture/Tromp-Taylor scoring.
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

#define MAX_N 9
#define MAX_CELLS (MAX_N * MAX_N)

typedef struct {
    int n;
    u8 board[MAX_CELLS]; // 0=empty, 1=black, 2=white
    u64 hash;
} GoBoard;

static u64 ZOB[MAX_CELLS][3];

static void init_zobrist(void) {
    u64 seed = 0x20160128a1fa6001ULL;
    for (int i = 0; i < MAX_CELLS; i++) {
        ZOB[i][0] = 0;
        ZOB[i][1] = splitmix64(&seed);
        ZOB[i][2] = splitmix64(&seed);
    }
}

static u64 compute_hash(const GoBoard *g) {
    u64 h = 0;
    for (int i = 0; i < g->n * g->n; i++) h ^= ZOB[i][g->board[i]];
    return h;
}

static int has_liberty_and_collect(const GoBoard *g, int start, u8 color, u8 *group, int *glen) {
    int n = g->n, cells = n * n;
    u8 vis[MAX_CELLS];
    int q[MAX_CELLS];
    memset(vis, 0, (unsigned long)cells);
    int head = 0, tail = 0;
    q[tail++] = start;
    vis[start] = 1;
    *glen = 0;
    int libs = 0;
    while (head < tail) {
        int p = q[head++];
        group[(*glen)++] = (u8)p;
        int r = p / n, c = p % n;
        const int dr[4] = {-1, 1, 0, 0}, dc[4] = {0, 0, -1, 1};
        for (int d = 0; d < 4; d++) {
            int nr = r + dr[d], nc = c + dc[d];
            if (nr < 0 || nr >= n || nc < 0 || nc >= n) continue;
            int np = nr * n + nc;
            if (g->board[np] == 0) libs++;
            else if (g->board[np] == color && !vis[np]) {
                vis[np] = 1;
                q[tail++] = np;
            }
        }
    }
    return libs > 0;
}

static int play_move(GoBoard *g, int pos, u8 color) {
    int n = g->n;
    if (pos < 0 || pos >= n * n || g->board[pos] != 0) return 0;
    GoBoard tmp = *g;
    tmp.board[pos] = color;
    tmp.hash ^= ZOB[pos][color];
    u8 opp = (u8)(3 - color);
    int r = pos / n, c = pos % n;
    const int dr[4] = {-1, 1, 0, 0}, dc[4] = {0, 0, -1, 1};
    u8 group[MAX_CELLS];
    int glen = 0;
    for (int d = 0; d < 4; d++) {
        int nr = r + dr[d], nc = c + dc[d];
        if (nr < 0 || nr >= n || nc < 0 || nc >= n) continue;
        int np = nr * n + nc;
        if (tmp.board[np] == opp && !has_liberty_and_collect(&tmp, np, opp, group, &glen)) {
            for (int k = 0; k < glen; k++) {
                int idx = group[k];
                tmp.hash ^= ZOB[idx][opp];
                tmp.board[idx] = 0;
            }
        }
    }
    if (!has_liberty_and_collect(&tmp, pos, color, group, &glen)) return 0; // suicide
    *g = tmp;
    return 1;
}

static double tromp_taylor(const GoBoard *g, double komi) {
    int n = g->n, cells = n * n;
    int black = 0, white = 0;
    u8 vis[MAX_CELLS];
    memset(vis, 0, (unsigned long)cells);
    for (int i = 0; i < cells; i++) {
        if (g->board[i] == 1) black++;
        else if (g->board[i] == 2) white++;
        else if (!vis[i]) {
            int q[MAX_CELLS], head = 0, tail = 0;
            q[tail++] = i;
            vis[i] = 1;
            int touch_b = 0, touch_w = 0;
            while (head < tail) {
                int p = q[head++], r = p / n, c = p % n;
                const int dr[4] = {-1, 1, 0, 0}, dc[4] = {0, 0, -1, 1};
                for (int d = 0; d < 4; d++) {
                    int nr = r + dr[d], nc = c + dc[d];
                    if (nr < 0 || nr >= n || nc < 0 || nc >= n) continue;
                    int np = nr * n + nc;
                    if (g->board[np] == 1) touch_b = 1;
                    else if (g->board[np] == 2) touch_w = 1;
                    else if (!vis[np]) { vis[np] = 1; q[tail++] = np; }
                }
            }
            if (touch_b && !touch_w) black += tail;
            else if (touch_w && !touch_b) white += tail;
        }
    }
    return (double)black - (double)white - komi;
}

typedef struct {
    int n_actions;
    int visits[MAX_CELLS];
    double w_sum[MAX_CELLS];
    double prior[MAX_CELLS];
    u8 legal[MAX_CELLS];
} MctsNode;

static int select_puct(const MctsNode *node, double c_puct) {
    int total_n = 0;
    for (int a = 0; a < node->n_actions; a++) total_n += node->visits[a];
    double sqrt_total = paper_sqrt((double)(total_n > 0 ? total_n : 1));
    int best_a = -1;
    double best_score = -1e30;
    for (int a = 0; a < node->n_actions; a++) {
        if (!node->legal[a]) continue;
        double q = node->visits[a] > 0 ? (node->w_sum[a] / (double)node->visits[a]) : 0.0;
        double u = c_puct * node->prior[a] * sqrt_total / (1.0 + (double)node->visits[a]);
        double s = q + u;
        if (s > best_score) {
            best_score = s;
            best_a = a;
        }
    }
    return best_a;
}

int paper_main(void) {
    init_zobrist();
    u64 digest = 0xcbf29ce484222325ULL;

    // 1. Capture + Zobrist consistency on 5x5 Go
    GoBoard g;
    memset(&g, 0, sizeof(g));
    g.n = 5;
    int ok = 1;
    // Surround (1,1) white stone at (0,1), (2,1), (1,0), (1,2)
    ok &= play_move(&g, 1 * 5 + 1, 2);
    ok &= play_move(&g, 0 * 5 + 1, 1);
    ok &= play_move(&g, 2 * 5 + 1, 1);
    ok &= play_move(&g, 1 * 5 + 0, 1);
    ok &= play_move(&g, 1 * 5 + 2, 1);
    int captured = (g.board[1 * 5 + 1] == 0);
    int zob_ok = (g.hash == compute_hash(&g));
    // Suicide into eye (1,1) as white must be rejected
    int suicide_rejected = (play_move(&g, 1 * 5 + 1, 2) == 0);
    if (!ok || !captured || !zob_ok || !suicide_rejected) return 1;
    fnv_u64(&digest, g.hash);

    // 2. AlphaGo PUCT MCTS search on 9x9 board (400 simulations)
    GoBoard root;
    memset(&root, 0, sizeof(root));
    root.n = 9;
    play_move(&root, 4 * 9 + 4, 1);
    play_move(&root, 2 * 9 + 2, 2);
    play_move(&root, 6 * 9 + 6, 1);

    MctsNode m;
    memset(&m, 0, sizeof(m));
    m.n_actions = 81;
    u64 rng = 0xdeadbeefcafebabeULL;
    double p_sum = 0.0;
    for (int a = 0; a < 81; a++) {
        m.legal[a] = (root.board[a] == 0) ? 1 : 0;
        if (m.legal[a]) {
            m.prior[a] = 0.01 + (double)(splitmix64(&rng) & 0xffffULL) / 65536.0;
            p_sum += m.prior[a];
        }
    }
    for (int a = 0; a < 81; a++) m.prior[a] /= p_sum;

    const int sims = 400;
    for (int s = 0; s < sims; s++) {
        int a = select_puct(&m, 1.5);
        if (a < 0) return 2;
        GoBoard sim = root;
        if (!play_move(&sim, a, 2)) {
            m.legal[a] = 0;
            continue;
        }
        // Deterministic fast rollout (12 plies) + Tromp-Taylor evaluation
        u8 turn = 1;
        for (int ply = 0; ply < 12; ply++) {
            int cand = (int)(splitmix64(&rng) % 81ULL);
            play_move(&sim, cand, turn);
            turn = (u8)(3 - turn);
        }
        double score = tromp_taylor(&sim, 6.5);
        double v = score > 0.0 ? -1.0 : 1.0; // value from White's perspective
        m.visits[a] += 1;
        m.w_sum[a] += v;
    }

    int total_v = 0, best_a = 0, best_v = -1;
    for (int a = 0; a < 81; a++) {
        total_v += m.visits[a];
        if (m.visits[a] > best_v) { best_v = m.visits[a]; best_a = a; }
        fnv_u64(&digest, (u64)m.visits[a]);
        fnv_u64(&digest, dbl_bits(m.w_sum[a]));
    }
    if (total_v != sims) return 3;

    pstr("PASS alphago-capture-zobrist: 1\n");
    pstr("PASS alphago-puct-sims: "); pdec(total_v); pstr("\n");
    pstr("PASS alphago-best-move: "); pdec(best_a); pstr(" visits="); pdec(best_v); pstr("\n");
    pstr("PASS alphago-digest: "); phex(digest, 16); pstr("\n");
    return 0;
}
