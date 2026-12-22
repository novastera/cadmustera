#ifndef CADMUSTERA_H
#define CADMUSTERA_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Return codes: 0 ok, 1 invalid argument, 2 invalid options, 3 extraction
   failed, 4 serialization failed. Release every returned string with
   cadmustera_free_string. Extraction blocks: call it off the main thread. */

char* cadmustera_capabilities_json(void);

/* Writes document.md, document.json and images/ into out_dir; out_json is a
   summary: metadata, assets, warnings. */
int32_t cadmustera_extract_to_dir_json(
    const char* path_ptr,
    const char* out_dir_ptr,
    const char* options_json_ptr,
    char** out_json,
    char** out_error
);

int32_t cadmustera_extract_bytes_json(
    const uint8_t* data_ptr,
    size_t data_len,
    const char* filename_ptr,
    const char* options_json_ptr,
    char** out_json,
    char** out_error
);

int32_t cadmustera_extract_file_json(
    const char* path_ptr,
    const char* options_json_ptr,
    char** out_json,
    char** out_error
);

void cadmustera_free_string(char* ptr);

#ifdef __cplusplus
}
#endif

#endif /* CADMUSTERA_H */
