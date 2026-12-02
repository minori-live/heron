#include <sentry.h>

#ifdef _WIN32
#define HERON_API __declspec(dllexport)
#else
#define HERON_API __attribute__((visibility("default")))
#endif

/* Rust supplies absolute, verified package/cache paths and a committed epoch.
 * No document, file name, identity, breadcrumb or attachment enters this ABI. */
HERON_API int heron_crash_start(const char *dsn, const char *database,
    const char *handler, const char *release) {
    sentry_options_t *options = sentry_options_new();
    if (!options) return 1;
    sentry_options_set_dsn(options, dsn);
    sentry_options_set_database_path(options, database);
    sentry_options_set_handler_path(options, handler);
    sentry_options_set_release(options, release);
    sentry_options_set_environment(options, "production");
    sentry_options_set_require_user_consent(options, 1);
    sentry_options_set_auto_session_tracking(options, 0);
    sentry_options_set_max_breadcrumbs(options, 0);
    sentry_options_set_traces_sample_rate(options, 0.0);
    sentry_options_set_send_client_reports(options, 0);
    sentry_options_set_cache_keep(options, SENTRY_CACHE_KEEP_NONE);
    sentry_options_set_http_retry(options, 0);
    sentry_options_set_crashpad_limit_stack_capture_to_sp(options, 1);
    int status = sentry_init(options);
    if (status == 0) sentry_user_consent_give();
    return status;
}

HERON_API void heron_crash_revoke(void) { sentry_user_consent_revoke(); }
HERON_API void heron_crash_close(void) { sentry_close(); }

#ifdef HERON_DIAGNOSTICS_SMOKE
/* Absent from every release library. Called only by the isolated test child. */
HERON_API void heron_local_smoke_crash(void) { sentry_crash(); }
#endif
