/*
 * REF-FIXTURE: palloc_cleanup.tsv
 * REF-SOURCES: src/core/ngx_palloc.c src/os/unix/ngx_alloc.c
 * REF-LDFLAGS: -Wl,--wrap=free -Wl,--wrap=close -Wl,--wrap=unlink
 *
 * Cleanup registration and dispatch with the unmodified ngx_palloc.c.
 * Trace operations:
 *   K:<id>:<size>  ngx_pool_cleanup_add(size), handler = marker writing the
 *                  int id into the first 4 data bytes; emits "K<id>"
 *   N:<size>       ngx_pool_cleanup_add(size), handler left NULL
 *   O:<fd>         ngx_pool_cleanup_add(sizeof(ngx_pool_cleanup_file_t)),
 *                  handler = ngx_pool_cleanup_file
 *   D:<fd>         same, handler = ngx_pool_delete_file
 *   P:<n>          ngx_palloc(n)                 -> "S<b>:<off>" | "L<slot>"
 *   R:<fd>         ngx_pool_run_cleanup_file(fd) -> "RUN" if it closed a file,
 *                  "MISS" otherwise
 * K/N/O/D output "<node>/<data>" ("-" for NULL data).
 *
 * close() and unlink() made by NGINX are intercepted with --wrap; no real
 * file is touched. Deterministic results, as in the Rust model:
 *   close(fd):   emits "C<fd>"; fails with EIO when fd % 7 == 0;
 *   unlink(name) (name is the decimal fd): emits "D<fd>"; fails with
 *                ENOENT when fd % 5 == 0, else EACCES when fd % 11 == 0.
 * NGINX logs failed closes at NGX_LOG_ALERT and failed deletes other than
 * ENOENT at NGX_LOG_CRIT; both are counted through ngx_log_error_core().
 *
 * Columns: pool size | trace | pool->max | block count | current block |
 *          outputs | block states | large states |
 *          handlers in registration order ('0' NULL, 'K', 'O', 'D') |
 *          events over the whole run, ngx_destroy_pool() included |
 *          ALERT count | CRIT count | free() calls by ngx_destroy_pool().
 */

#include <ngx_config.h>
#include <ngx_core.h>

#include "common.h"

#define REF_CUSTOM_LOG
#include "stubs.h"
#include "palloc_common.h"
#include "palloc_trace.h"


#define MAX_EVENTS  4096
#define MAX_NODES   4096


static char    events[MAX_EVENTS * 16];
static char   *ev;
static size_t  alerts, criticals;
static char    names[MAX_NODES][16];


void
ngx_log_error_core(ngx_uint_t level, ngx_log_t *log, ngx_err_t err,
    const char *fmt, ...)
{
    if (level == NGX_LOG_ALERT) {
        alerts++;

    } else if (level == NGX_LOG_CRIT) {
        criticals++;
    }
}


static void
event(char kind, int v)
{
    ev += sprintf(ev, "%s%c%d", ev == events ? "" : ",", kind, v);
}


int __real_close(int fd);
int __real_unlink(const char *name);


int
__wrap_close(int fd)
{
    event('C', fd);

    if (fd % 7 == 0) {
        errno = EIO;
        return -1;
    }

    return 0;
}


int
__wrap_unlink(const char *name)
{
    int  fd;

    fd = atoi(name);
    event('D', fd);

    if (fd % 5 == 0) {
        errno = ENOENT;
        return -1;
    }

    if (fd % 11 == 0) {
        errno = EACCES;
        return -1;
    }

    return 0;
}


static void
marker(void *data)
{
    int  id;

    memcpy(&id, data, sizeof(int));
    event('K', id);
}


int
main(int argc, char **argv)
{
    static char                *ops[MAX_OPS];
    static char                 out[MAX_OPS * 32];
    static ngx_pool_cleanup_t  *nodes[MAX_NODES];

    ref_t                     r;
    ngx_pool_t               *pool;
    ngx_pool_cleanup_t       *c;
    ngx_pool_cleanup_file_t  *cf;
    size_t                    nops, i, nparts, nnodes, size;
    char                     *parts[4], *o, *before, tok[64], data[32];
    char                      handlers[MAX_NODES + 1];
    int                       id;
    void                     *p;

    ref_stubs_init();
    ref_palloc_init();
    ref_open(&r, argc, argv);

    while (ref_next(&r)) {
        ref_fields(&r, 13);
        pool = ref_create_pool(&r, (size_t) ref_u64(&r, r.f[0], 10));

        ev = events;
        *ev = '\0';
        alerts = 0;
        criticals = 0;

        nops = ref_split(r.f[1], ',', ops, MAX_OPS);
        o = out;

        for (i = 0; i < nops; i++) {
            nparts = ref_split(ops[i], ':', parts, 4);

            if (nparts < 2) {
                ref_die(&r, "bad operation");
            }

            id = (int) ref_i64(&r, parts[1]);

            switch (parts[0][0]) {

            case 'P':
                p = ngx_palloc(pool, (size_t) id);

                if (p == NULL) {
                    ref_die(&r, "ngx_palloc failed");
                }

                ref_render(pool, p, tok);
                break;

            case 'R':
                before = ev;
                ngx_pool_run_cleanup_file(pool, (ngx_fd_t) id);
                strcpy(tok, ev != before ? "RUN" : "MISS");
                break;

            case 'K':
            case 'N':
            case 'O':
            case 'D':
                if (parts[0][0] == 'K') {
                    size = (size_t) ref_u64(&r, parts[2], 10);

                } else if (parts[0][0] == 'N') {
                    size = (size_t) id;

                } else {
                    size = sizeof(ngx_pool_cleanup_file_t);
                }

                c = ngx_pool_cleanup_add(pool, size);

                if (c == NULL) {
                    ref_die(&r, "ngx_pool_cleanup_add failed");
                }

                if (parts[0][0] == 'K') {
                    if (size < sizeof(int)) {
                        ref_die(&r, "marker data too small");
                    }

                    memcpy(c->data, &id, sizeof(int));
                    c->handler = marker;

                } else if (parts[0][0] == 'O' || parts[0][0] == 'D') {
                    if (i >= MAX_NODES) {
                        ref_die(&r, "too many nodes");
                    }

                    snprintf(names[i], sizeof(names[i]), "%d", id);
                    cf = c->data;
                    cf->fd = (ngx_fd_t) id;
                    cf->name = (u_char *) names[i];
                    cf->log = &ref_pool_log;
                    c->handler = (parts[0][0] == 'O') ? ngx_pool_cleanup_file
                                                      : ngx_pool_delete_file;
                }

                ref_render(pool, c, tok);

                if (c->data) {
                    ref_render(pool, c->data, data);

                } else {
                    strcpy(data, "-");
                }

                sprintf(tok + strlen(tok), "/%s", data);
                break;

            default:
                ref_die(&r, "bad operation");
            }

            o += sprintf(o, "%s%s", i ? "," : "", tok);
        }

        ref_eq(&r, "operations", r.f[5], out);
        ref_check_pool(&r, pool, r.f[2], r.f[3], r.f[4], r.f[6], r.f[7]);

        nnodes = 0;

        for (c = pool->cleanup; c; c = c->next) {
            if (nnodes == MAX_NODES) {
                ref_die(&r, "too many cleanup nodes");
            }

            nodes[nnodes++] = c;
        }

        for (i = 0; i < nnodes; i++) {
            c = nodes[nnodes - 1 - i];
            handlers[i] = c->handler == NULL ? '0'
                          : c->handler == marker ? 'K'
                          : c->handler == ngx_pool_cleanup_file ? 'O'
                          : c->handler == ngx_pool_delete_file ? 'D' : '?';
        }

        handlers[nnodes] = '\0';
        ref_eq(&r, "handlers", r.f[8], nnodes ? handlers : "-");

        ref_frees = 0;
        ref_count_frees = 1;
        ngx_destroy_pool(pool);
        ref_count_frees = 0;

        ref_eq(&r, "events", r.f[9], ev != events ? events : "-");
        ref_eq_i64(&r, "close alerts", r.f[10], (long long) alerts);
        ref_eq_i64(&r, "delete criticals", r.f[11], (long long) criticals);
        ref_eq_i64(&r, "free calls", r.f[12], (long long) ref_frees);
    }

    return ref_close(&r);
}
