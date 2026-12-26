#include <spawn.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <fcntl.h>
#include <sys/wait.h>
#include <unistd.h>
extern char **environ;
/* susp <sample file> <seconds at most> <program> <args>: samples a program from its first
   instruction (macOS `sample`); its standard input is this one's. */
int main(int c, char **v) {
    posix_spawnattr_t a; posix_spawnattr_init(&a); posix_spawnattr_setflags(&a, POSIX_SPAWN_START_SUSPENDED);
    posix_spawn_file_actions_t f; posix_spawn_file_actions_init(&f); posix_spawn_file_actions_addopen(&f, 1, "/dev/null", O_WRONLY, 0); posix_spawn_file_actions_adddup2(&f, 1, 2);
    pid_t p, s; if (posix_spawn(&p, v[3], &f, &a, v + 3, environ)) return 1;
    char pid[16]; snprintf(pid, sizeof pid, "%d", p);
    /* (On GitHub's Macs only root may look at another process.) */
    char *sa[] = {"sudo", "-n", "sample", pid, v[2], "1", "-mayDie", "-file", v[1], 0}, **s0 = getenv("CI") ? sa : sa + 2;
    posix_spawnp(&s, s0[0], &f, 0, s0, environ); usleep(900000); kill(p, SIGCONT); int st; waitpid(p, &st, 0); waitpid(s, &st, 0); return 0;
}
