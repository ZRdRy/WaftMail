// Samples every process an app is responsible for, without root (macOS).
//
//   sampler <root pid> <interval ms> <out.csv>      (interval 0: one tick, then exit)
//
// Each tick it lists all processes and keeps those whose responsible process is <root pid>
// (responsibility_get_pid_responsible_for_pid: how WebKit's WebContent, Networking and GPU
// XPC services are attributed to the app that uses them), or whose parent is <root pid>, or
// <root pid> itself. Per kept process it writes one CSV row from proc_pid_rusage
// (RUSAGE_INFO_V6): phys_footprint and its lifetime peak, user and system CPU time (ns),
// disk bytes read and written, energy, and the GPU time the IOAccelerator user clients that
// process created have used (IORegistry "AppUsage" / accumulatedGPUTime, ns). It stops when
// <root pid> has exited, or on SIGTERM/SIGINT.
//
// Build: clang -O2 -framework IOKit -framework CoreFoundation -o sampler sampler.c
#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/IOKitLib.h>
#include <errno.h>
#include <libproc.h>
#include <mach/mach_time.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/time.h>
#include <unistd.h>

extern int responsibility_get_pid_responsible_for_pid(pid_t pid);

static volatile sig_atomic_t stop = 0;
static void on_signal(int sig) { (void)sig; stop = 1; }

#define MAX_GPU 4096
static int gpu_pid[MAX_GPU];
static unsigned long long gpu_ns[MAX_GPU];
static int gpu_count;

static void add_gpu(int pid, unsigned long long ns) {
  for (int i = 0; i < gpu_count; i++) {
    if (gpu_pid[i] == pid) { gpu_ns[i] += ns; return; }
  }
  if (gpu_count < MAX_GPU) { gpu_pid[gpu_count] = pid; gpu_ns[gpu_count] = ns; gpu_count++; }
}

static unsigned long long gpu_of(int pid) {
  for (int i = 0; i < gpu_count; i++) if (gpu_pid[i] == pid) return gpu_ns[i];
  return 0;
}

// Sums accumulatedGPUTime per creating pid over every IOAccelerator user client.
static void read_gpu(void) {
  gpu_count = 0;
  io_iterator_t accelerators;
  if (IOServiceGetMatchingServices(kIOMainPortDefault, IOServiceMatching("IOAccelerator"), &accelerators) != KERN_SUCCESS) return;
  io_object_t accel;
  while ((accel = IOIteratorNext(accelerators))) {
    io_iterator_t children;
    if (IORegistryEntryGetChildIterator(accel, kIOServicePlane, &children) == KERN_SUCCESS) {
      io_object_t child;
      while ((child = IOIteratorNext(children))) {
        CFTypeRef creator = IORegistryEntryCreateCFProperty(child, CFSTR("IOUserClientCreator"), kCFAllocatorDefault, 0);
        CFTypeRef usage = IORegistryEntryCreateCFProperty(child, CFSTR("AppUsage"), kCFAllocatorDefault, 0);
        if (creator && CFGetTypeID(creator) == CFStringGetTypeID() && usage && CFGetTypeID(usage) == CFArrayGetTypeID()) {
          char text[256];
          int pid = -1;
          if (CFStringGetCString(creator, text, sizeof text, kCFStringEncodingUTF8)) sscanf(text, "pid %d", &pid);
          unsigned long long total = 0;
          for (CFIndex i = 0; i < CFArrayGetCount(usage); i++) {
            CFTypeRef entry = CFArrayGetValueAtIndex(usage, i);
            if (CFGetTypeID(entry) != CFDictionaryGetTypeID()) continue;
            CFTypeRef n = CFDictionaryGetValue(entry, CFSTR("accumulatedGPUTime"));
            long long v = 0;
            if (n && CFGetTypeID(n) == CFNumberGetTypeID() && CFNumberGetValue(n, kCFNumberSInt64Type, &v) && v > 0) total += (unsigned long long)v;
          }
          if (pid > 0) add_gpu(pid, total);
        }
        if (creator) CFRelease(creator);
        if (usage) CFRelease(usage);
        IOObjectRelease(child);
      }
      IOObjectRelease(children);
    }
    IOObjectRelease(accel);
  }
  IOObjectRelease(accelerators);
}

static double now_ms(void) {
  struct timeval tv;
  gettimeofday(&tv, NULL);
  return tv.tv_sec * 1000.0 + tv.tv_usec / 1000.0;
}

int main(int argc, char **argv) {
  if (argc < 4) {
    fprintf(stderr, "usage: sampler <root pid> <interval ms> <out.csv>\n");
    return 2;
  }
  pid_t root = (pid_t)atoi(argv[1]);
  int interval = atoi(argv[2]);
  FILE *out = fopen(argv[3], "w");
  if (!out) { perror(argv[3]); return 1; }
  signal(SIGTERM, on_signal);
  signal(SIGINT, on_signal);
  mach_timebase_info_data_t tb;
  mach_timebase_info(&tb);
  fprintf(out, "t_ms,pid,resp,ppid,name,footprint,max_footprint,user_ns,sys_ns,disk_read,disk_written,energy_nj,gpu_ns,resident\n");
  int cap = 8192;
  pid_t *pids = malloc(sizeof(pid_t) * cap);
  while (!stop) {
    double t = now_ms();
    if (kill(root, 0) != 0 && errno == ESRCH) break;
    int n = proc_listallpids(pids, sizeof(pid_t) * cap);
    if (n < 0) n = 0;
    read_gpu();
    for (int i = 0; i < n; i++) {
      pid_t pid = pids[i];
      if (pid <= 0) continue;
      int resp = responsibility_get_pid_responsible_for_pid(pid);
      struct proc_bsdinfo bsd;
      int ppid = -1;
      if (proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &bsd, sizeof bsd) == (int)sizeof bsd) ppid = (int)bsd.pbi_ppid;
      if (pid != root && resp != root && ppid != root) continue;
      struct rusage_info_v6 ri;
      if (proc_pid_rusage(pid, RUSAGE_INFO_V6, (rusage_info_t *)&ri) != 0) continue;
      char name[2 * MAXCOMLEN + 1] = "";
      char path[PROC_PIDPATHINFO_MAXSIZE];
      if (proc_pidpath(pid, path, sizeof path) > 0) {
        const char *base = strrchr(path, '/');
        snprintf(name, sizeof name, "%s", base ? base + 1 : path);
      } else {
        proc_name(pid, name, sizeof name);
      }
      for (char *c = name; *c; c++) if (*c == ',') *c = ' ';
      unsigned long long user = ri.ri_user_time * tb.numer / tb.denom;
      unsigned long long sys = ri.ri_system_time * tb.numer / tb.denom;
      fprintf(out, "%.1f,%d,%d,%d,%s,%llu,%llu,%llu,%llu,%llu,%llu,%llu,%llu,%llu\n", t, pid, resp, ppid, name,
              ri.ri_phys_footprint, ri.ri_lifetime_max_phys_footprint, user, sys, ri.ri_diskio_bytesread,
              ri.ri_diskio_byteswritten, ri.ri_energy_nj, gpu_of(pid), ri.ri_resident_size);
    }
    fflush(out);
    if (interval <= 0) break;
    double spent = now_ms() - t;
    double wait = interval - spent;
    if (wait > 0) usleep((useconds_t)(wait * 1000));
  }
  fclose(out);
  return 0;
}
