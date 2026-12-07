/* f1_telemetry: FastF1-style telemetry processing in C over real race telemetry (fetch_fastf1.py).
 *
 * Reads car.csv, pos.csv and laps.csv. For every lap it prints lines that must equal, character for
 * character, the ones real FastF1 prints from f1_fastf1.py: the lap slice, integrated distance
 * (FastF1's rule: ds = Speed / 3.6 * dt, first dt = first Time), relative and differential distance,
 * and the time at fixed distances (numpy.interp). Those lines start with "lap ", "  rel_" and "  t_at_".
 *
 * The "  x-" lines are this program's own analysis, with no outside reference: gear shifts, throttle
 * and brake use, corner apex speeds, third-of-lap times, linear (not FastF1's quadratic) merge of
 * positions onto car timestamps, and the time delta between the two cars along distance.
 *
 * No libm. Build with -ffp-contract=off. Original work written for ounce-core (MIT).
 */
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#define MAX_ROWS 8192
#define MAX_LAPS 16

typedef struct {
	char driver[4];
	long ms;
	double speed, rpm, throttle;
	int gear, brake, drs;
} Car;
typedef struct {
	char driver[4];
	long ms;
	double x, y, z;
} Pos;
typedef struct {
	char driver[4];
	int number;
	long start, end;
} Lap;
typedef struct {
	int n;
	double t[MAX_ROWS], d[MAX_ROWS], total_s;
} Trace;

static Car car[MAX_ROWS];
static Pos pos[MAX_ROWS];
static Lap laps[MAX_LAPS];
static Trace traces[MAX_LAPS];
static int ncar, npos, nlaps;

static FILE *open_csv(const char *dir, const char *name)
{
	char path[1024], header[256];
	snprintf(path, sizeof(path), "%s/%s", dir, name);
	FILE *f = fopen(path, "r");
	if (!f || !fgets(header, sizeof(header), f)) {
		fprintf(stderr, "cannot read %s\n", path);
		exit(2);
	}
	return f;
}

static void load(const char *dir)
{
	FILE *f = open_csv(dir, "car.csv");
	Car c;
	while (ncar < MAX_ROWS && fscanf(f, " %3[^,],%ld,%lf,%lf,%d,%lf,%d,%d", c.driver, &c.ms, &c.speed, &c.rpm,
					 &c.gear, &c.throttle, &c.brake, &c.drs) == 8)
		car[ncar++] = c;
	fclose(f);
	f = open_csv(dir, "pos.csv");
	Pos p;
	while (npos < MAX_ROWS && fscanf(f, " %3[^,],%ld,%lf,%lf,%lf", p.driver, &p.ms, &p.x, &p.y, &p.z) == 5)
		pos[npos++] = p;
	fclose(f);
	f = open_csv(dir, "laps.csv");
	Lap l;
	while (nlaps < MAX_LAPS && fscanf(f, " %3[^,],%d,%ld,%ld", l.driver, &l.number, &l.start, &l.end) == 4)
		laps[nlaps++] = l;
	fclose(f);
	if (ncar == MAX_ROWS || npos == MAX_ROWS || nlaps == MAX_LAPS) {
		fprintf(stderr, "input does not fit the fixed buffers\n");
		exit(2);
	}
}

/* numpy.interp: clamp outside the range, linear inside. xs ascending. */
static double interp(double x, const double *xs, const double *ys, int n)
{
	if (x <= xs[0])
		return ys[0];
	if (x >= xs[n - 1])
		return ys[n - 1];
	int lo = 0, hi = n - 1;
	while (hi - lo > 1) {
		int mid = (lo + hi) / 2;
		if (xs[mid] <= x)
			lo = mid;
		else
			hi = mid;
	}
	return ys[lo] + (ys[hi] - ys[lo]) / (xs[hi] - xs[lo]) * (x - xs[lo]);
}

static uint64_t fnv(uint64_t h, double v)
{
	uint64_t u;
	memcpy(&u, &v, sizeof(u));
	for (int i = 0; i < 8; i++) {
		h ^= (u >> (8 * i)) & 0xff;
		h *= 1099511628211ULL;
	}
	return h;
}

static void lap_report(int li)
{
	const Lap *l = &laps[li];
	Trace *tr = &traces[li];
	static const Car *s[MAX_ROWS];
	int n = 0;
	for (int i = 0; i < ncar; i++)
		if (!strcmp(car[i].driver, l->driver) && car[i].ms >= l->start && car[i].ms <= l->end)
			s[n++] = &car[i];
	if (n < 2) {
		fprintf(stderr, "lap with fewer than two samples\n");
		exit(2);
	}
	double dist = 0.0, dsum = 0.0, dmax = 0.0, prev = 0.0;
	double vmax = 0.0, vmin = 1000.0;
	for (int i = 0; i < n; i++) {
		double t = (double)(s[i]->ms - l->start) / 1000.0;
		double dt = i ? t - prev : t;
		double ds = s[i]->speed / 3.6 * dt;
		prev = t;
		dist += ds;
		dsum += ds;
		if (ds > dmax)
			dmax = ds;
		if (s[i]->speed > vmax)
			vmax = s[i]->speed;
		if (s[i]->speed < vmin)
			vmin = s[i]->speed;
		tr->t[i] = t;
		tr->d[i] = dist;
	}
	tr->n = n;
	tr->total_s = (double)(l->end - l->start) / 1000.0;
	printf("lap driver=%s n=%d samples=%d time_ms=%ld dist_m=%.6f vmax=%.6f vmin=%.6f\n", l->driver, l->number, n,
	       l->end - l->start, dist, vmax, vmin);
	printf("  rel_last=%.9f diff_sum=%.6f diff_max=%.6f\n", tr->d[n - 1] / dist, dsum, dmax);
	printf("  t_at_700m");
	for (int k = 0; k < 8; k++)
		printf(" %.6f", interp((double)k * 700.0, tr->d, tr->t, n));
	printf("\n");

	int up = 0, down = 0, full = 0, zones = 0, apexes = 0, drs = 0;
	for (int i = 0; i < n; i++) {
		full += s[i]->throttle >= 98; /* car 4 reads at most 98 in this session */
		drs += s[i]->drs > 0;
		if (s[i]->brake && (i == 0 || !s[i - 1]->brake))
			zones++;
		if (i) {
			up += s[i]->gear > s[i - 1]->gear;
			down += s[i]->gear < s[i - 1]->gear;
		}
	}
	printf("  x-use upshifts=%d downshifts=%d full_throttle=%.3f brake_zones=%d drs_samples=%d\n", up, down,
	       (double)full / n, zones, drs);

	printf("  x-apex");
	for (int i = 4; i < n - 4; i++) { /* slowest sample within +-4 samples and clearly below the lap top */
		int low = s[i]->speed < vmax - 30;
		for (int k = -4; k <= 4 && low; k++)
			low = k < 0 ? s[i]->speed < s[i + k]->speed : s[i]->speed <= s[i + k]->speed;
		if (low) {
			printf(" %.0fm:%.3f", tr->d[i], s[i]->speed);
			apexes++;
		}
	}
	printf(" count=%d\n", apexes);

	double a = interp(tr->d[n - 1] / 3.0, tr->d, tr->t, n);
	double b = interp(tr->d[n - 1] * 2.0 / 3.0, tr->d, tr->t, n);
	printf("  x-thirds %.3f %.3f %.3f\n", a, b - a, tr->total_s - b);

	/* Positions interpolated onto car timestamps: path length from positions vs integrated speed. */
	static double pt[MAX_ROWS], px[MAX_ROWS], py[MAX_ROWS];
	int m = 0;
	for (int i = 0; i < npos; i++)
		if (!strcmp(pos[i].driver, l->driver)) {
			pt[m] = (double)pos[i].ms;
			px[m] = pos[i].x;
			py[m] = pos[i].y;
			m++;
		}
	uint64_t h = 14695981039346656037ULL;
	double path = 0.0, lx = 0.0, ly = 0.0;
	for (int i = 0; i < n; i++) {
		double x = interp((double)s[i]->ms, pt, px, m) / 10.0; /* position units are 1/10 m */
		double y = interp((double)s[i]->ms, pt, py, m) / 10.0;
		if (i) {
			double sq = (x - lx) * (x - lx) + (y - ly) * (y - ly);
			path += __builtin_sqrt(sq); /* FSQRT, no libm call with -fno-math-errno */
		}
		lx = x;
		ly = y;
		h = fnv(fnv(fnv(h, x), y), tr->d[i]);
	}
	printf("  x-merge path_m=%.3f hash=%016llx\n", path, (unsigned long long)h);
}

int main(int argc, char **argv)
{
	load(argc > 1 ? argv[1] : ".");
	if (!ncar || !npos || !nlaps) {
		fprintf(stderr, "empty sample\n");
		return 2;
	}
	for (int i = 0; i < nlaps; i++)
		lap_report(i);
	/* Delta time (second car minus first) along distance, same lap number. */
	for (int i = 0; i < nlaps; i++)
		for (int j = i + 1; j < nlaps; j++) {
			if (laps[i].number != laps[j].number || !strcmp(laps[i].driver, laps[j].driver))
				continue;
			printf("x-delta lap=%d %s-%s", laps[i].number, laps[j].driver, laps[i].driver);
			for (int k = 1; k <= 13; k++) {
				double d = 400.0 * k;
				printf(" %+.3f", interp(d, traces[j].d, traces[j].t, traces[j].n) -
							 interp(d, traces[i].d, traces[i].t, traces[i].n));
			}
			printf(" flag=%+.3f\n", traces[j].total_s - traces[i].total_s);
		}
	return 0;
}
