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
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#include <sys/wait.h>

int main(int argc, char **argv) {
    if (argc != 3 || (strcmp(argv[1], "preview") && strcmp(argv[1], "erase")))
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
    rpmtxn txn = rpmtxnBegin(ts, RPMTXN_WRITE);
    if (!txn || rpmtsOpenDB(ts, O_RDWR)) return 5;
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
