/* C interface of the Rust library, for mobile apps.
 *
 * Text is UTF-8 and NUL-terminated. Every returned string must be released
 * with birdcam_string_free. All calls block: use a background queue. */
#ifndef BIRDCAM_H
#define BIRDCAM_H

#include <stddef.h>
#include <stdint.h>

typedef struct BirdcamCamera BirdcamCamera;
typedef struct BirdcamStream BirdcamStream;

/* JSON list of the supported models, with their Bluetooth wake profiles. */
char *birdcam_models(void);

/* `host` may be NULL for the model's usual address. NULL if unknown model. */
BirdcamCamera *birdcam_open(const char *model, const char *host);
void birdcam_close(BirdcamCamera *camera);

/* Returns {"ok": value} or {"error": "message"}. */
char *birdcam_call(const BirdcamCamera *camera, const char *method, const char *params_json);

enum {
    BIRDCAM_FORMAT = 0, /* data = avcC record, a = width, b = height */
    BIRDCAM_FRAME = 1,  /* data = length-prefixed NAL units, a = keyframe,
                         * b = time since the previous frame, in 1/90000 s */
    BIRDCAM_FAILED = 2, /* data = reason text (not NUL-terminated) */
};

/* Runs on the stream's thread; `data` is only valid during the call. */
typedef void (*BirdcamStreamCallback)(void *context, int32_t kind, const uint8_t *data,
                                      size_t length, int32_t a, int32_t b);

BirdcamStream *birdcam_stream_start(const char *url, BirdcamStreamCallback callback,
                                    void *context);
/* Blocks until the session is closed; no callback runs afterwards. */
void birdcam_stream_stop(BirdcamStream *stream);

void birdcam_string_free(char *text);

#endif
