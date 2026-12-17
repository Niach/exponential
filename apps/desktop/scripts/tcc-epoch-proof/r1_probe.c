// #EXP-2827 review R1: can a spawned-suspended child be told apart from one
// that someone resumed early (it ran, exec'd and stopped again)? Prints what
// proc_pid_rusage and proc_pidinfo(PROC_PIDTBSDINFO) report for both.
// Throwaway-Mac probe only; nothing is asserted.
#include <libproc.h>
#include <signal.h>
#include <spawn.h>
#include <stdio.h>
#include <sys/resource.h>
#include <sys/wait.h>
#include <unistd.h>

extern char **environ;

static void report(pid_t pid, const char *label) {
    struct rusage_info_v4 ri = {0};
    struct proc_bsdinfo bi = {0};
    int r = proc_pid_rusage(pid, RUSAGE_INFO_V4, (rusage_info_t *)&ri);
    int b = proc_pidinfo(pid, PROC_PIDTBSDINFO, 0, &bi, sizeof bi);
    printf("R1 | %-28s | rusage=%d user_ns=%llu sys_ns=%llu instructions=%llu cycles=%llu | bsdinfo=%d flags=0x%x status=%u start=%llu.%06llu\n",
           label, r, ri.ri_user_time, ri.ri_system_time, ri.ri_instructions, ri.ri_cycles,
           b, bi.pbi_flags, bi.pbi_status, bi.pbi_start_tvsec, bi.pbi_start_tvusec);
}

static pid_t spawn_suspended(char *const argv[]) {
    posix_spawnattr_t attrs;
    posix_spawnattr_init(&attrs);
    posix_spawnattr_setflags(&attrs, POSIX_SPAWN_START_SUSPENDED);
    pid_t pid = 0;
    posix_spawn(&pid, argv[0], NULL, &attrs, argv, environ);
    return pid;
}

int main(void) {
    char *never[] = {"/bin/sleep", "30", NULL};
    pid_t a = spawn_suspended(never);
    usleep(500000);
    report(a, "suspended, never ran");
    // Resumed early: it runs, exec's another image and stops itself.
    char *ran[] = {"/bin/sh", "-c", "exec /bin/sh -c 'kill -STOP $$; exec /bin/sleep 30'", NULL};
    pid_t b = spawn_suspended(ran);
    usleep(300000);
    report(b, "suspended, before resume");
    kill(b, SIGCONT);
    usleep(800000);
    report(b, "resumed, exec'd, stopped");
    kill(a, SIGKILL); kill(b, SIGKILL);
    waitpid(a, NULL, 0); waitpid(b, NULL, 0);
    return 0;
}
