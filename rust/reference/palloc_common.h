/*
 * Shared pool introspection for the ngx_palloc.c verifiers.
 *
 * The verifiers run the unmodified src/core/ngx_palloc.c and
 * src/os/unix/ngx_alloc.c, then describe the real ngx_pool_t state in the
 * fixture notation used by the Rust tests:
 *   small allocation  "S<block>:<offset>"  block = position in the d.next
 *                     chain (0 = the pool itself), offset from block start;
 *   large allocation  "L<slot>"            slot = record position in
 *                     creation order (pool->large is newest-first);
 *   block state       "<d.last offset>:<d.failed>" per block;
 *   large state       '1' live / '0' freed record, in creation order.
 * Pool model: Linux x86_64, ngx_pagesize = 4096, NGX_DEBUG_PALLOC off.
 */

#ifndef REF_PALLOC_COMMON_H
#define REF_PALLOC_COMMON_H


#define REF_MAX_BLOCKS  1024
#define REF_MAX_LARGE   1024


static ngx_log_t  ref_pool_log;


static void
ref_palloc_init(void)
{
    ngx_pagesize = 4096;
    ref_pool_log.log_level = NGX_LOG_DEBUG;
}


static ngx_pool_t *
ref_create_pool(ref_t *r, size_t size)
{
    ngx_pool_t  *pool;

    pool = ngx_create_pool(size, &ref_pool_log);

    if (pool == NULL) {
        ref_die(r, "ngx_create_pool(%zu) failed", size);
    }

    return pool;
}


static size_t
ref_blocks(ngx_pool_t *pool, ngx_pool_t **out)
{
    ngx_pool_t  *p;
    size_t       n;

    n = 0;

    for (p = pool; p; p = p->d.next) {
        if (n == REF_MAX_BLOCKS) {
            abort();
        }

        out[n++] = p;
    }

    return n;
}


/* Large records in creation order (reversed pool->large list). */

static size_t
ref_large(ngx_pool_t *pool, ngx_pool_large_t **out)
{
    ngx_pool_large_t  *l;
    size_t             n, i;
    ngx_pool_large_t  *tmp;

    n = 0;

    for (l = pool->large; l; l = l->next) {
        if (n == REF_MAX_LARGE) {
            abort();
        }

        out[n++] = l;
    }

    for (i = 0; i < n / 2; i++) {
        tmp = out[i];
        out[i] = out[n - 1 - i];
        out[n - 1 - i] = tmp;
    }

    return n;
}


/* Appends "S<b>:<off>" or "L<slot>" for p; returns 0 if p is unknown. */

static int
ref_render(ngx_pool_t *pool, void *p, char *out)
{
    static ngx_pool_t        *blocks[REF_MAX_BLOCKS];
    static ngx_pool_large_t  *large[REF_MAX_LARGE];
    size_t                    nb, nl, i;
    u_char                   *u;

    u = p;
    nb = ref_blocks(pool, blocks);

    for (i = 0; i < nb; i++) {
        if (u >= (u_char *) blocks[i] && u < blocks[i]->d.end) {
            sprintf(out, "S%zu:%zu", i, (size_t) (u - (u_char *) blocks[i]));
            return 1;
        }

        /* a zero-size small allocation may sit exactly at d.end */
        if (u == blocks[i]->d.end && u == blocks[i]->d.last) {
            sprintf(out, "S%zu:%zu", i, (size_t) (u - (u_char *) blocks[i]));
            return 1;
        }
    }

    nl = ref_large(pool, large);

    for (i = 0; i < nl; i++) {
        if (large[i]->alloc == p) {
            sprintf(out, "L%zu", i);
            return 1;
        }
    }

    strcpy(out, "?");
    return 0;
}


static size_t
ref_block_index(ngx_pool_t *pool, ngx_pool_t *block)
{
    static ngx_pool_t  *blocks[REF_MAX_BLOCKS];
    size_t              nb, i;

    nb = ref_blocks(pool, blocks);

    for (i = 0; i < nb; i++) {
        if (blocks[i] == block) {
            return i;
        }
    }

    return (size_t) -1;
}


/* Checks max, block count, current block, block states and large states. */

static void
ref_check_pool(ref_t *r, ngx_pool_t *pool, const char *max,
    const char *nblocks, const char *current, const char *states,
    const char *large_states)
{
    static ngx_pool_t        *blocks[REF_MAX_BLOCKS];
    static ngx_pool_large_t  *large[REF_MAX_LARGE];
    static char               buf[REF_MAX_BLOCKS * 24];
    size_t                    nb, nl, i;
    char                     *p;

    ref_eq_i64(r, "pool max", max, (long long) pool->max);

    nb = ref_blocks(pool, blocks);
    ref_eq_i64(r, "block count", nblocks, (long long) nb);
    ref_eq_i64(r, "current block", current,
               (long long) ref_block_index(pool, pool->current));

    p = buf;

    for (i = 0; i < nb; i++) {
        p += sprintf(p, "%s%zu:%lu", i ? "," : "",
                     (size_t) (blocks[i]->d.last - (u_char *) blocks[i]),
                     (unsigned long) blocks[i]->d.failed);
    }

    ref_eq(r, "block states", states, buf);

    nl = ref_large(pool, large);

    for (i = 0; i < nl; i++) {
        buf[i] = large[i]->alloc ? '1' : '0';
    }

    buf[nl] = '\0';
    ref_eq(r, "large states", large_states, nl ? buf : "-");
}


/* Checks n bytes of a fresh allocation (zeroed if calloc), then fills 0x39. */

static void
ref_touch(ref_t *r, void *p, size_t n, int zeroed)
{
    u_char  *u;
    size_t   i;

    u = p;

    if (zeroed) {
        r->checked++;

        for (i = 0; i < n; i++) {
            if (u[i] != 0) {
                r->failed++;
                fprintf(stderr, "%s:%zu: ngx_pcalloc byte %zu not zero\n",
                        r->path, r->lineno, i);
                break;
            }
        }
    }

    memset(u, 0x39, n);
}


/* Splits a ',' separated trace in place. */

static size_t
ref_split(char *s, char sep, char **out, size_t max)
{
    size_t  n;

    n = 0;

    for ( ;; ) {
        if (n == max) {
            abort();
        }

        out[n++] = s;
        s = strchr(s, sep);

        if (s == NULL) {
            return n;
        }

        *s++ = '\0';
    }
}


#endif /* REF_PALLOC_COMMON_H */
