// The shared mail code (native/crates/waftmail-core), as the phone app calls it.
//
// Everything goes through one function: `waft_call` with a method name and a JSON object of
// arguments. Answers and events come back through the listener given to `waft_start`, on a
// thread of the mail code's own, never on the caller's.

#ifndef WAFT_CORE_H
#define WAFT_CORE_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

enum {
    WAFT_RESULT = 0,   // The JSON result of a call. Its last message.
    WAFT_ERROR = 1,    // A JSON string or object saying why the call failed. Its last message.
    WAFT_PARTIAL = 2,  // A JSON string: text so far of an answer still being written.
    WAFT_EVENT = 3,    // {"name": "...", "payload": ...}; call_id is 0.
};

/// `json` is UTF-8, `length` bytes, not NUL-terminated, and only valid during the call.
typedef void (*waft_listener)(int32_t kind, uint64_t call_id, const uint8_t *json, uintptr_t length);

/// Opens the mailbox and starts the mail code. Call once per process, off the main thread:
/// opening an older database upgrades it. Returns NULL when it is open, or a JSON object
/// {"stage": "...", "detail": "..."} to show, which `waft_free` releases.
char *waft_start(const char *options_json, waft_listener listener);

/// Runs `method`. `params` is a JSON object (or NULL for none), copied before this returns.
/// Returns at once; the answer arrives as one WAFT_RESULT or WAFT_ERROR with this `call_id`.
void waft_call(uint64_t call_id, const char *method, const uint8_t *params, uintptr_t length);

void waft_free(char *text);

#ifdef __cplusplus
}
#endif

#endif
