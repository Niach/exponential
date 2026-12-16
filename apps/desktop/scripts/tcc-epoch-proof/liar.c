// #EXP-2827 review C1: what a program could put in place of the copied
// canary (throwaway-Mac test only). Mode "exec": connect to the app's
// socket, say "false", then exec the genuine canary (same pid, a new image).
// Mode "fork": a child says "false" while this process execs the genuine
// canary. Mode "child": say "false" first and never exec; start the genuine
// canary as a child (disclaimed, so macOS judges it by itself) and wait: the
// app must ignore the liar and take the genuine canary's answer.
// Review D1, run BESIDE the app's own canary (argv[3] = the app's copied
// canary): "plain" starts that genuine canary NOT disclaimed (macOS judges
// this program), so it connects first with a forged verdict; "plainlink" does
// the same from its own copy with a symlink `answer.sock` to the app's
// socket; "idle" holds three silent connections. The app must take only its
// own child's answer.
#include <dlfcn.h>
#include <spawn.h>
#include <string.h>
#include <stdio.h>
#include <stdlib.h>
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

static int plain(const char *exe) {
    pid_t pid;
    char *const args[] = {(char *)exe, NULL};
    if (posix_spawn(&pid, exe, NULL, NULL, args, environ) != 0) return 4;
    int status;
    waitpid(pid, &status, 0);
    return 0;
}

int main(int argc, char **argv) {
    if (argc < 4) return 2;
    if (strcmp(argv[1], "plain") == 0) return plain(argv[3]);
    if (strcmp(argv[1], "plainlink") == 0) {
        // argv[3] = <dir>/ExpTccCanary.app/Contents/MacOS/exp-tcc-canary
        char bundle[1024], own[1024], link[1024], exe[1024], cmd[4096];
        snprintf(bundle, sizeof bundle, "%s/../../..", argv[3]);
        char tmpl[] = "/tmp/exp-liar.XXXXXX";
        if (!mkdtemp(tmpl)) return 5;
        snprintf(own, sizeof own, "%s/ExpTccCanary.app", tmpl);
        snprintf(cmd, sizeof cmd, "/usr/bin/ditto '%s' '%s'", bundle, own);
        if (system(cmd) != 0) return 6;
        snprintf(link, sizeof link, "%s/answer.sock", tmpl);
        if (symlink(argv[2], link) != 0) return 7;
        snprintf(exe, sizeof exe, "%s/Contents/MacOS/exp-tcc-canary", own);
        return plain(exe);
    }
    if (strcmp(argv[1], "idle") == 0) {
        for (int i = 0; i < 3; i++) {
            int fd = socket(AF_UNIX, SOCK_STREAM, 0);
            struct sockaddr_un address = {0};
            address.sun_family = AF_UNIX;
            strncpy(address.sun_path, argv[2], sizeof(address.sun_path) - 1);
            connect(fd, (struct sockaddr *)&address, sizeof(address));
        }
        sleep(6);
        return 0;
    }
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
