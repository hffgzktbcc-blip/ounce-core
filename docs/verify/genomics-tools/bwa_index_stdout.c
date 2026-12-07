/* bwa_index_stdout: run upstream BWA's own bwa_index() and write the five index files to stdout.
 *
 * ounce-core keeps guest writes in memory, so the files `bwa index` creates under /tmp are gone when
 * the process exits. This driver calls the unmodified bwa_index() from libbwa.a and then streams each
 * file as one header line "FILE <ext> <bytes>\n" followed by the raw bytes.
 *
 * Provenance: original work written for ounce-core (MIT); BWA itself is linked, not copied.
 */
#include <stdio.h>
#include <stdlib.h>

int bwa_index(int argc, char *argv[]); /* bwa/bwtindex.c */

int main(int argc, char *argv[])
{
	static const char *const ext[] = {"amb", "ann", "bwt", "pac", "sa"};
	char *args[] = {"index", "-p", "/tmp/ref", NULL, NULL};
	if (argc != 2) {
		fprintf(stderr, "usage: bwa_index_stdout <ref.fa>\n");
		return 2;
	}
	args[3] = argv[1];
	if (bwa_index(4, args) != 0)
		return 1;
	for (size_t i = 0; i < sizeof(ext) / sizeof(ext[0]); i++) {
		char path[32];
		snprintf(path, sizeof(path), "/tmp/ref.%s", ext[i]);
		FILE *f = fopen(path, "rb");
		if (!f || fseek(f, 0, SEEK_END) != 0)
			return 1;
		long n = ftell(f);
		if (n < 0 || fseek(f, 0, SEEK_SET) != 0)
			return 1;
		char *buf = malloc((size_t)n + 1);
		if (!buf || fread(buf, 1, (size_t)n, f) != (size_t)n)
			return 1;
		printf("FILE %s %ld\n", ext[i], n);
		fwrite(buf, 1, (size_t)n, stdout);
		free(buf);
		fclose(f);
	}
	return fflush(stdout) != 0;
}
