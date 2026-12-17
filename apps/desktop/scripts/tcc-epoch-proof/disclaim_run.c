// #EXP-2827: start a program with its macOS "responsibility" disclaimed, so
// TCC judges THAT program's own signature (the canary), never its parent's.
// Throwaway-Mac proof only (canary section of proof.sh).
#include <dlfcn.h>
#include <spawn.h>
#include <stdio.h>
#include <sys/wait.h>

extern char **environ;

int main(int argc, char **argv) {
    if (argc < 2) return 2;
    posix_spawnattr_t attrs;
    posix_spawnattr_init(&attrs);
    int (*disclaim)(posix_spawnattr_t *, int) = (int (*)(posix_spawnattr_t *, int))dlsym(RTLD_DEFAULT, "responsibility_spawnattrs_setdisclaim");
    if (!disclaim) { fprintf(stderr, "responsibility_spawnattrs_setdisclaim missing\n"); return 3; }
    disclaim(&attrs, 1);
    pid_t pid;
    if (posix_spawn(&pid, argv[1], NULL, &attrs, argv + 1, environ) != 0) return 4;
    int status = 0;
    waitpid(pid, &status, 0);
    return WIFEXITED(status) ? WEXITSTATUS(status) : 5;
}
