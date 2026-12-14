// Runs a command as its own responsible process (macOS): its XPC services (WebKit's
// WebContent, Networking and GPU processes) are then attributed to it, not to the app
// that launched the shell. Execs in place, so the pid stays the same.
#include <spawn.h>
#include <stdio.h>
#include <string.h>
#include <errno.h>
extern char **environ;
extern int responsibility_spawnattrs_setdisclaim(posix_spawnattr_t *attrs, int disclaim);
int main(int argc, char **argv) {
  if (argc < 2) { fprintf(stderr, "usage: disclaim command [args...]\n"); return 2; }
  posix_spawnattr_t attr; posix_spawnattr_init(&attr);
  int err = responsibility_spawnattrs_setdisclaim(&attr, 1);
  if (err) { fprintf(stderr, "disclaim: %s\n", strerror(err)); return 1; }
  posix_spawnattr_setflags(&attr, POSIX_SPAWN_SETEXEC);
  pid_t pid; err = posix_spawnp(&pid, argv[1], NULL, &attr, argv + 1, environ);
  fprintf(stderr, "disclaim: %s: %s\n", argv[1], strerror(err));
  return 127;
}
