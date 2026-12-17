/* Disposable fixture only. No alternate targets, system database or install
 * actions. This is NOT a polkit helper and must not be installed as one. */
#include <rpm/header.h>
#include <rpm/rpmdb.h>
#include <rpm/rpmlib.h>
#include <rpm/rpmmacro.h>
#include <rpm/rpmps.h>
#include <rpm/rpmts.h>
#include <rpm/rpmte.h>
#include <fcntl.h>
#include <poll.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/wait.h>

int main(int argc, char **argv) {
    /* This read-only query lets the runner reject an old prebuilt helper. */
    if (argc == 2 && !strcmp(argv[1], "--fixture-version")) {
        puts("yezi-rpm-txn-v2");
        return 0;
    }
    if (argc != 3 || (strcmp(argv[1], "preview") && strcmp(argv[1], "erase") &&
        strcmp(argv[1], "lock-check") && strcmp(argv[1], "contender")))
        return 2;
    /* invoker mounts ONLY its new private root at this exact path; ordinary
     * callers cannot change which package or database is targeted. */
    const char *root = "/tmp/yezi-048-rpm-private";
    if (access("/tmp/yezi-048-rpm-private/db/yezi-048-fixture-marker", F_OK) != 0 ||
        rpmReadConfigFiles(NULL, NULL) != 0 ||
        rpmDefineMacro(NULL, "_dbpath /db", RMIL_CMDLINE) != 0) return 3;
    rpmts ts = rpmtsCreate();
    if (!ts || rpmtsSetRootDir(ts, root)) return 4;
    /* Read the database only after the same transaction set holds its write
     * lock. Keep that handle through verification, erase, and readback. */
    if (!strcmp(argv[1], "contender") && write(STDOUT_FILENO, "R", 1) != 1) return 12;
    rpmtxn txn = rpmtxnBegin(ts, RPMTXN_WRITE);
    if (!txn || rpmtsOpenDB(ts, O_RDWR)) return 5;
    if (!strcmp(argv[1], "lock-check")) {
        int fds[2], status = 0, rc = 12;
        if (pipe(fds)) return 12;
        pid_t child = fork();
        if (!child) {
            close(fds[0]);
            if (dup2(fds[1], STDOUT_FILENO) < 0) _exit(12);
            close(fds[1]);
            execl(argv[0], argv[0], "contender", argv[2], (char *)NULL);
            _exit(12);
        }
        close(fds[1]);
        if (child < 0) return 12;
        struct pollfd ready = {.fd=fds[0], .events=POLLIN};
        char marker;
        int started = poll(&ready, 1, 5000) == 1 && read(fds[0], &marker, 1) == 1 && marker == 'R';
        close(fds[0]);
        pid_t done = 0;
        if (started) for (int i=0; i<40 && !done; i++) {
            done = waitpid(child, &status, WNOHANG);
            if (!done) usleep(25000);
        }
        if (done == child) {
            /* A nonwaiting RPM reports failure to obtain the foreign lock. */
            if (WIFEXITED(status) && WEXITSTATUS(status)==5) rc=0;
        } else if (started && done==0) {
            /* Some RPM configurations wait: only releasing the holder can make
             * this independent preview finish. No participant requests erasure. */
            rpmtxnEnd(txn); txn = NULL;
            for (int i=0; i<200 && !done; i++) {
                done = waitpid(child,&status,WNOHANG);
                if (!done) usleep(25000);
            }
            if (done==child && WIFEXITED(status) && !WEXITSTATUS(status)) rc=0;
        }
        if (!done) { kill(child,SIGTERM); waitpid(child,NULL,0); }
        if (txn) rpmtxnEnd(txn);
        rpmtsFree(ts);
        return rc;
    }
    const char *name = "yezi-048-sample";
    rpmdbMatchIterator it = rpmtsInitIterator(ts, RPMDBI_NAME, name, 0);
    Header h = it ? rpmdbNextIterator(it) : NULL;
    int rc = 6;
    if (h) {
        char *identity = headerFormat(h, "%{NEVRA}|%{DBINSTANCE}|%{INSTALLTID}", NULL);
        int same = identity && !strcmp(identity, argv[2]);
        free(identity);
        if (same && rpmtsAddEraseElement(ts, h, 0) == 0 &&
            rpmdbNextIterator(it) == NULL) rc = 0;
    }
    rpmdbFreeIterator(it);
    if (!rc) {
        rpmte item = rpmtsElement(ts, 0);
        if (rpmtsNElements(ts) != 1 || !item || rpmteType(item) != TR_REMOVED ||
            strcmp(rpmteN(item), name) || rpmtsCheck(ts)) rc = 7;
        rpmps problems = rpmtsProblems(ts);
        if (rpmpsNumProblems(problems)) rc = 8;
        rpmpsFree(problems);
    }
    /* Ask DNF 4 for its read-only answer with this very rpmdb generation
     * locked. This path is exclusively an unprivileged private-root fixture. */
    const char *scenario = getenv("YEZI_RPM_FIXTURE_POLICY");
    if (!rc && scenario) {
        if (strcmp(scenario, "ordinary") && strcmp(scenario, "protected")) return 11;
        pid_t child = fork();
        if (!child) {
            execl("/usr/bin/python3", "python3", "-B", "scripts/test-dnf4-private-policy.py",
                  "verdict", scenario, (char *)NULL);
            _exit(12);
        }
        int status;
        if (child < 0 || waitpid(child, &status, 0) != child ||
            !WIFEXITED(status) || WEXITSTATUS(status) != 0) rc = 11;
    }
    if (!rc && !strcmp(argv[1], "erase")) {
        if (rpmtsOrder(ts) || rpmtsRun(ts, NULL, 0)) rc = 9;
        it = rpmtsInitIterator(ts, RPMDBI_NAME, name, 0);
        if (it && rpmdbNextIterator(it)) rc = 10;
        rpmdbFreeIterator(it);
    }
    rpmtxnEnd(txn);
    rpmtsFree(ts);
    return rc;
}
