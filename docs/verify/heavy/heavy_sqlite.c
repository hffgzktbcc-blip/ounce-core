/* Heavyweight workload: SQLite in-memory database with N thousand rows (first-party driver, MIT).
 * Usage: heavy_sqlite [thousands of rows] (default 1000). Inserts rows in one transaction, builds two
 * indexes, runs aggregate, join and ordering queries, and prints every result row plus a digest. */
#include "heavy_common.h"
#include "sqlite3.h"

static uint64_t digest = HEAVY_FNV_INIT;
static int print_row(void *tag, int nc, char **v, char **names) {
    (void)names;
    printf("%s:", (const char *)tag);
    for (int i = 0; i < nc; i++) {
        const char *s = v[i] ? v[i] : "NULL";
        printf(" %s", s);
        digest = heavy_fnv(digest, s, strlen(s));
    }
    putchar('\n');
    return 0;
}
static void run(sqlite3 *db, const char *tag, const char *sql) {
    char *err = NULL;
    if (sqlite3_exec(db, sql, print_row, (void *)tag, &err) != SQLITE_OK) { printf("%s: error %s\n", tag, err); exit(1); }
}

int main(int argc, char **argv) {
    size_t rows = heavy_arg_mb(argc, argv, 1000) * 1000;
    sqlite3 *db;
    if (sqlite3_open(":memory:", &db) != SQLITE_OK) { puts("open failed"); return 1; }
    run(db, "setup", "PRAGMA cache_size=-262144; CREATE TABLE ev(id INTEGER PRIMARY KEY, user INT, kind TEXT, ms INT, note TEXT);"
                     "CREATE TABLE usr(id INTEGER PRIMARY KEY, region TEXT);");
    run(db, "begin", "BEGIN");
    sqlite3_stmt *st;
    sqlite3_prepare_v2(db, "INSERT INTO ev(user,kind,ms,note) VALUES(?,?,?,?)", -1, &st, NULL);
    static const char *kinds[] = {"view", "click", "buy", "error", "login"};
    char note[64];
    for (size_t i = 0; i < rows; i++) {
        uint64_t r = heavy_next();
        snprintf(note, sizeof note, "n%llu-%llu", (unsigned long long)(r % 9973), (unsigned long long)(i % 101));
        sqlite3_bind_int(st, 1, (int)(r % 50000));
        sqlite3_bind_text(st, 2, kinds[(r >> 20) % 5], -1, SQLITE_STATIC);
        sqlite3_bind_int(st, 3, (int)((r >> 32) % 5000));
        sqlite3_bind_text(st, 4, note, -1, SQLITE_TRANSIENT);
        if (sqlite3_step(st) != SQLITE_DONE) { puts("insert failed"); return 1; }
        sqlite3_reset(st);
    }
    sqlite3_finalize(st);
    sqlite3_prepare_v2(db, "INSERT INTO usr(id,region) VALUES(?,?)", -1, &st, NULL);
    static const char *regions[] = {"af", "eu", "na", "sa", "ap"};
    for (int u = 0; u < 50000; u++) {
        sqlite3_bind_int(st, 1, u);
        sqlite3_bind_text(st, 2, regions[heavy_next() % 5], -1, SQLITE_STATIC);
        sqlite3_step(st);
        sqlite3_reset(st);
    }
    sqlite3_finalize(st);
    run(db, "commit", "COMMIT");
    run(db, "index", "CREATE INDEX ev_user ON ev(user); CREATE INDEX ev_kind_ms ON ev(kind, ms);");
    run(db, "count", "SELECT COUNT(*), SUM(ms), MIN(ms), MAX(ms) FROM ev");
    run(db, "by_kind", "SELECT kind, COUNT(*), AVG(ms), SUM(ms) FROM ev GROUP BY kind ORDER BY kind");
    run(db, "by_region", "SELECT u.region, COUNT(*), SUM(e.ms) FROM ev e JOIN usr u ON u.id = e.user GROUP BY u.region ORDER BY u.region");
    run(db, "top_users", "SELECT user, COUNT(*) AS c, SUM(ms) FROM ev GROUP BY user ORDER BY c DESC, user LIMIT 10");
    run(db, "slow", "SELECT id, user, kind, ms, note FROM ev WHERE kind = 'error' AND ms >= 4990 ORDER BY ms DESC, id LIMIT 10");
    run(db, "distinct", "SELECT COUNT(DISTINCT note) FROM ev");
    run(db, "integrity", "PRAGMA integrity_check");
    sqlite3_close(db);
    printf("rows %zu digest %016llx\n", rows, (unsigned long long)digest);
    return 0;
}
