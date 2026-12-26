#pragma once

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct PortPilotHandle PortPilotHandle;

// Callback invoked from background threads with UTF-8 JSON event strings.
// Event payloads are valid only for the duration of the callback; copy if needed.
typedef void (*PortPilotEventCallback)(void* user_data, const char* event_json_utf8);

// Initializes the PortPilot Rust core engine with the given portable data directory
// (pass NULL or "" to auto-select <exe_dir>/data with fallback to %LOCALAPPDATA%\PortPilot).
PortPilotHandle* pp_init(
    const char* data_dir_utf8,
    PortPilotEventCallback cb,
    void* user_data);

// Stops all active streams, flushes logs, shuts down the Tokio runtime, and frees the handle.
// Does NOT touch or terminate verge-mihomo; open proxy ports continue listening.
void pp_shutdown(PortPilotHandle* handle);

// Executes a JSON command action synchronously (call from a worker thread in UI apps).
// Returns a newly allocated UTF-8 JSON string that MUST be freed via pp_free_string().
char* pp_invoke_json(
    PortPilotHandle* handle,
    const char* action_utf8,
    const char* payload_json_utf8);

// Frees a string returned by pp_invoke_json().
void pp_free_string(char* ptr);

// Starts a real-time stream ("traffic", "connections", or "logs").
// Returns 0 on success, non-zero on error.
int32_t pp_start_stream(PortPilotHandle* handle, const char* stream_kind_utf8);

// Stops a real-time stream ("traffic", "connections", "logs", or "all").
// Returns 0 on success, non-zero on error.
int32_t pp_stop_stream(PortPilotHandle* handle, const char* stream_kind_utf8);

#ifdef __cplusplus
}
#endif
