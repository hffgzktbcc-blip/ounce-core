/* Ounce-Core TCC self-compile driver (first-party, MIT).
 *
 * Runs TinyCC's own main() on the command line given (which must contain "-o /tmp/<name>"),
 * then writes that output file to stdout, so a run under `ounce-core run-elf` (whose guest files
 * live in an in-memory /tmp) can be compared byte for byte with a native run of the same ELF.
 * Build: compile tcc.c with ONE_SOURCE=1 and -Dmain=tcc_main, plus this file. */
#include <stdio.h>
#include <string.h>

int tcc_main(int argc, char **argv);

int main(int argc, char **argv)
{
    const char *out = NULL;
    for (int i = 1; i + 1 < argc; i++)
        if (strcmp(argv[i], "-o") == 0)
            out = argv[i + 1];
    if (!out || strncmp(out, "/tmp/", 5) != 0) {
        fprintf(stderr, "tcc_driver: need -o /tmp/<file>\n");
        return 2;
    }
    int rc = tcc_main(argc, argv);
    if (rc != 0) {
        fprintf(stderr, "tcc_driver: tcc exited %d\n", rc);
        return rc;
    }
    FILE *f = fopen(out, "rb");
    if (!f) {
        perror("tcc_driver: open output");
        return 3;
    }
    char buf[65536];
    size_t n, total = 0;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) {
        if (fwrite(buf, 1, n, stdout) != n)
            return 4;
        total += n;
    }
    fclose(f);
    fflush(stdout);
    fprintf(stderr, "tcc_driver: wrote %zu bytes\n", total);
    return 0;
}
