/*
 * Trace interpreter shared by palloc_large.c, palloc_memalign.c and
 * palloc_lifecycle.c. Operations (each produces one output token and one
 * reference slot, addressed by its 0-based position in the trace):
 *   A:<n>        ngx_palloc        -> "S<b>:<off>" | "L<slot>"
 *   N:<n>        ngx_pnalloc       -> same
 *   C:<n>        ngx_pcalloc       -> same; bytes must be zero
 *   M:<al>:<n>   ngx_pmemalign     -> "L<slot>@<p % al>" | "ERR" (NULL)
 *   F:<i>        ngx_pfree(ref i)  -> "OK" | "DECLINED"; slot becomes empty
 *   R            ngx_reset_pool    -> "RESET"; slot is empty
 * Every returned allocation is filled with 0x39 after it is checked.
 *
 * Frees made by NGINX are counted through -Wl,--wrap=free while
 * ref_count_frees is set (only around calls into ngx_palloc.c).
 */

#ifndef REF_PALLOC_TRACE_H
#define REF_PALLOC_TRACE_H


#define MAX_OPS  4096


static int     ref_count_frees;
static size_t  ref_frees;

/* Set around calls into ngx_palloc.c; used by fault-injection verifiers. */
static int     ref_count_allocs;


void __real_free(void *p);


void
__wrap_free(void *p)
{
    if (ref_count_frees) {
        ref_frees++;
    }

    __real_free(p);
}


/*
 * NULL results: "ERR" for M, a fatal error for A/N/C, unless
 * ref_trace_null_token is set (fault-injection fixtures), in which case
 * every NULL result is written as that token.
 */

static const char  *ref_trace_null_token;


/*
 * Executes operation i (op is modified in place), records refs[i] and
 * writes its output token. Returns 1 for a reset, 0 otherwise.
 */

static int
ref_trace_step(ref_t *r, ngx_pool_t *pool, char *op, size_t i, void **refs,
    char *tok)
{
    size_t      nparts, n, al;
    char       *parts[4];
    void       *p;
    ngx_int_t   rc;

    nparts = ref_split(op, ':', parts, 4);
    refs[i] = NULL;

    if (strcmp(parts[0], "R") == 0 && nparts == 1) {
        ref_count_frees = 1;
        ngx_reset_pool(pool);
        ref_count_frees = 0;
        strcpy(tok, "RESET");
        return 1;
    }

    if (nparts < 2) {
        ref_die(r, "bad operation '%s'", parts[0]);
    }

    n = (size_t) ref_u64(r, parts[nparts - 1], 10);

    if (strcmp(parts[0], "F") == 0 && nparts == 2) {
        if (n >= i || refs[n] == NULL) {
            ref_die(r, "free of a non-allocation slot %zu", n);
        }

        ref_count_frees = 1;
        rc = ngx_pfree(pool, refs[n]);
        ref_count_frees = 0;

        strcpy(tok, rc == NGX_OK ? "OK" : rc == NGX_DECLINED ? "DECLINED" : "?");
        return 0;
    }

    al = 0;
    ref_count_allocs = 1;

    if (strcmp(parts[0], "A") == 0 && nparts == 2) {
        p = ngx_palloc(pool, n);

    } else if (strcmp(parts[0], "N") == 0 && nparts == 2) {
        p = ngx_pnalloc(pool, n);

    } else if (strcmp(parts[0], "C") == 0 && nparts == 2) {
        p = ngx_pcalloc(pool, n);

    } else if (strcmp(parts[0], "M") == 0 && nparts == 3) {
        al = (size_t) ref_u64(r, parts[1], 10);
        p = ngx_pmemalign(pool, n, al);

    } else {
        ref_count_allocs = 0;
        ref_die(r, "bad operation '%s'", parts[0]);
        p = NULL;
    }

    ref_count_allocs = 0;

    if (p == NULL) {
        if (ref_trace_null_token) {
            strcpy(tok, ref_trace_null_token);

        } else if (parts[0][0] == 'M') {
            strcpy(tok, "ERR");

        } else {
            ref_die(r, "unexpected allocation failure");
        }

        return 0;
    }

    refs[i] = p;
    ref_touch(r, p, n, parts[0][0] == 'C');
    ref_render(pool, p, tok);

    if (al) {
        sprintf(tok + strlen(tok), "@%zu", (size_t) p % al);
    }

    return 0;
}


/* Runs the trace; writes the joined output tokens; returns reset count. */

static size_t
ref_run_trace(ref_t *r, ngx_pool_t *pool, char *trace, char *out)
{
    static char  *ops[MAX_OPS];
    static void  *refs[MAX_OPS];
    static char   tok[64];

    size_t   nops, i, resets;
    char    *o;

    nops = ref_split(trace, ',', ops, MAX_OPS);
    resets = 0;
    o = out;

    for (i = 0; i < nops; i++) {
        resets += ref_trace_step(r, pool, ops[i], i, refs, tok);
        o += sprintf(o, "%s%s", i ? "," : "", tok);
    }

    return resets;
}


#endif /* REF_PALLOC_TRACE_H */
