/* C interface of the Rust library, for mobile apps.
 *
 * Text is UTF-8 and NUL-terminated. Every returned string must be released
 * with affut_string_free. All calls block: use a background queue. */
#ifndef AFFUT_H
#define AFFUT_H

#include <stddef.h>
#include <stdint.h>

typedef struct AffutCamera AffutCamera;
typedef struct AffutStream AffutStream;

/* JSON list of the supported models, with their Bluetooth wake profiles. */
char *affut_models(void);

/* `host` may be NULL for the model's usual address. NULL if unknown model. */
AffutCamera *affut_open(const char *model, const char *host);
void affut_close(AffutCamera *camera);

/* Returns {"ok": value} or {"error": "message"}. */
char *affut_call(const AffutCamera *camera, const char *method, const char *params_json);

enum {
    AFFUT_FORMAT = 0, /* data = avcC record, a = width, b = height */
    AFFUT_FRAME = 1,  /* data = length-prefixed NAL units, a = keyframe,
                         * b = time since the previous frame, in 1/90000 s */
    AFFUT_FAILED = 2, /* data = reason text (not NUL-terminated) */
};

/* Runs on the stream's thread; `data` is only valid during the call. */
typedef void (*AffutStreamCallback)(void *context, int32_t kind, const uint8_t *data,
                                      size_t length, int32_t a, int32_t b);

AffutStream *affut_stream_start(const char *url, AffutStreamCallback callback,
                                    void *context);
/* Blocks until the session is closed; no callback runs afterwards. */
void affut_stream_stop(AffutStream *stream);

void affut_string_free(char *text);

#endif
