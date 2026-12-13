/*
 * Minimal runtime stubs for verifiers that link NGINX code which touches
 * the global cycle or logging (for example ngx_alloc() via ngx_cycle->log).
 * Logging is a no-op unless the verifier defines REF_CUSTOM_LOG and its own
 * ngx_log_error_core().
 */

#ifndef REF_STUBS_H
#define REF_STUBS_H


static ngx_log_t    ref_log;
static ngx_cycle_t  ref_cycle;

volatile ngx_cycle_t  *ngx_cycle;


#ifndef REF_CUSTOM_LOG

void
ngx_log_error_core(ngx_uint_t level, ngx_log_t *log, ngx_err_t err,
    const char *fmt, ...)
{
}

#endif


static void
ref_stubs_init(void)
{
    ref_cycle.log = &ref_log;
    ngx_cycle = &ref_cycle;
}


#endif /* REF_STUBS_H */
