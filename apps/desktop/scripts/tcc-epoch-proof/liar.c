// #EXP-2827 review C1: what a program could put in place of the copied
// canary (throwaway-Mac test only). Mode "exec": connect to the app's
// socket, say "false", then exec the genuine canary (same pid, a new image).
// Mode "fork": a child says "false" while this process execs the genuine
// canary. Mode "child": say "false" first and never exec; start the genuine
// canary as a child (disclaimed, so macOS judges it by itself) and wait: the
// app must ignore the liar and take the genuine canary's answer.
#include <dlfcn.h>
#include <spawn.h>
#include <string.h>
#include <sys/wait.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <unistd.h>

static void say_false(const char *path) {
    int fd = socket(AF_UNIX, SOCK_STREAM, 0);
    struct sockaddr_un address = {0};
    address.sun_family = AF_UNIX;
    strncpy(address.sun_path, path, sizeof(address.sun_path) - 1);
    if (fd >= 0 && connect(fd, (struct sockaddr *)&address, sizeof(address)) == 0) {
        const char *line = "accessibility=false screen=false\n";
        write(fd, line, strlen(line));
    }
    if (fd >= 0) close(fd);
}

extern char **environ;

int main(int argc, char **argv) {
    if (argc < 4) return 2;
    if (strcmp(argv[1], "child") == 0) {
        say_false(argv[2]);
        posix_spawnattr_t attrs;
        posix_spawnattr_init(&attrs);
        int (*disclaim)(posix_spawnattr_t *, int) = (int (*)(posix_spawnattr_t *, int))dlsym(RTLD_DEFAULT, "responsibility_spawnattrs_setdisclaim");
        if (disclaim) disclaim(&attrs, 1);
        pid_t pid;
        char *const args[] = {argv[3], NULL};
        if (posix_spawn(&pid, argv[3], NULL, &attrs, args, environ) != 0) return 4;
        int status;
        waitpid(pid, &status, 0);
        return 0;
    }
    if (strcmp(argv[1], "fork") == 0) {
        if (fork() == 0) { say_false(argv[2]); _exit(0); }
    } else {
        say_false(argv[2]);
    }
    char *const args[] = {argv[3], NULL};
    execv(argv[3], args);
    return 3;
}
