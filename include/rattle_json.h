#ifndef RATTLE_JSON_H
#define RATTLE_JSON_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define RATTLE_DOM_TAG_NULL         1
#define RATTLE_DOM_TAG_FALSE        2
#define RATTLE_DOM_TAG_TRUE         3
#define RATTLE_DOM_TAG_STRING       4
#define RATTLE_DOM_TAG_NUMBER       5
#define RATTLE_DOM_TAG_ARRAY_OPEN   6
#define RATTLE_DOM_TAG_ARRAY_CLOSE  7
#define RATTLE_DOM_TAG_OBJECT_OPEN  8
#define RATTLE_DOM_TAG_OBJECT_CLOSE 9

typedef struct RattleDomParser RattleDomParser;

RattleDomParser *rattle_dom_parser_new(size_t tape_cap, size_t str_cap);
void rattle_dom_parser_free(RattleDomParser *parser);

/*
 * Parses `input[0..input_len]` using the AnTT/Rattle-verified RFC 8259 DOM Tape parser,
 * reusing `parser`'s internal tape and UTF-8 string buffers (zero mallocs once warmed).
 * Returns 0 on valid RFC 8259 JSON and populates `*out_tape`, `*out_tape_len`,
 * `*out_strings`, `*out_strings_len`; returns -1 on invalid JSON.
 */
int32_t rattle_dom_parse(
    RattleDomParser *parser,
    const uint8_t *input,
    size_t input_len,
    const uint64_t **out_tape,
    size_t *out_tape_len,
    const uint8_t **out_strings,
    size_t *out_strings_len
);

uint8_t rattle_dom_kind(const RattleDomParser *parser, size_t idx);
int32_t rattle_dom_object_get(
    const RattleDomParser *parser,
    size_t obj_idx,
    const uint8_t *key,
    size_t key_len,
    size_t *out_val_idx
);
int32_t rattle_dom_array_len(const RattleDomParser *parser, size_t arr_idx, size_t *out_len);
int32_t rattle_dom_array_at(const RattleDomParser *parser, size_t arr_idx, size_t n, size_t *out_elem_idx);
int32_t rattle_dom_as_str(const RattleDomParser *parser, size_t idx, const uint8_t **out_ptr, size_t *out_len);
int32_t rattle_dom_as_u64(const RattleDomParser *parser, size_t idx, uint64_t *out_val);
int32_t rattle_dom_as_i64(const RattleDomParser *parser, size_t idx, int64_t *out_val);
int32_t rattle_dom_as_f64(const RattleDomParser *parser, size_t idx, double *out_val);
int32_t rattle_dom_as_bool(const RattleDomParser *parser, size_t idx, uint8_t *out_val);

#ifdef __cplusplus
}
#endif

#endif /* RATTLE_JSON_H */
