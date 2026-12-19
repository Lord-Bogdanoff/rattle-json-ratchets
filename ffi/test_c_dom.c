#include "../include/rattle_json.h"
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static uint8_t *read_file(const char *path, size_t *out_len) {
    FILE *f = fopen(path, "rb");
    assert(f != NULL);
    fseek(f, 0, SEEK_END);
    long sz = ftell(f);
    assert(sz >= 0);
    fseek(f, 0, SEEK_SET);
    uint8_t *buf = (uint8_t *)malloc((size_t)sz + 1);
    assert(buf != NULL);
    size_t rd = fread(buf, 1, (size_t)sz, f);
    assert(rd == (size_t)sz);
    fclose(f);
    *out_len = (size_t)sz;
    return buf;
}

int main(int argc, char **argv) {
    const char *corpus_dir = (argc > 1) ? argv[1] : "corpus";
    char path[512];

    RattleDomParser *parser = rattle_dom_parser_new(1024, 4096);
    assert(parser != NULL);

    /* 1. Query twitter.json: statuses[0].user.screen_name == "aym0566x" */
    size_t len = 0;
    snprintf(path, sizeof(path), "%s/twitter.json", corpus_dir);
    uint8_t *twit = read_file(path, &len);
    const uint64_t *tape = NULL;
    size_t tape_len = 0;
    const uint8_t *strings = NULL;
    size_t str_len = 0;
    assert(rattle_dom_parse(parser, twit, len, &tape, &tape_len, &strings, &str_len) == 0);

    size_t statuses_idx = 0, st0_idx = 0, user_idx = 0, sn_idx = 0;
    assert(rattle_dom_object_get(parser, 0, (const uint8_t *)"statuses", 8, &statuses_idx) == 0);
    assert(rattle_dom_array_at(parser, statuses_idx, 0, &st0_idx) == 0);
    assert(rattle_dom_object_get(parser, st0_idx, (const uint8_t *)"user", 4, &user_idx) == 0);
    assert(rattle_dom_object_get(parser, user_idx, (const uint8_t *)"screen_name", 11, &sn_idx) == 0);
    const uint8_t *sn_ptr = NULL;
    size_t sn_len = 0;
    assert(rattle_dom_as_str(parser, sn_idx, &sn_ptr, &sn_len) == 0);
    assert(sn_len == 8 && memcmp(sn_ptr, "ayuu0123", 8) == 0);
    free(twit);

    /* 2. Query canada.json: features[0].geometry.coordinates[0][0][0] == -65.613616999999977 */
    snprintf(path, sizeof(path), "%s/canada.json", corpus_dir);
    uint8_t *can = read_file(path, &len);
    assert(rattle_dom_parse(parser, can, len, &tape, &tape_len, &strings, &str_len) == 0);
    size_t feats = 0, f0 = 0, geom = 0, coords = 0, ring0 = 0, pt0 = 0, lon_idx = 0;
    assert(rattle_dom_object_get(parser, 0, (const uint8_t *)"features", 8, &feats) == 0);
    assert(rattle_dom_array_at(parser, feats, 0, &f0) == 0);
    assert(rattle_dom_object_get(parser, f0, (const uint8_t *)"geometry", 8, &geom) == 0);
    assert(rattle_dom_object_get(parser, geom, (const uint8_t *)"coordinates", 11, &coords) == 0);
    assert(rattle_dom_array_at(parser, coords, 0, &ring0) == 0);
    assert(rattle_dom_array_at(parser, ring0, 0, &pt0) == 0);
    assert(rattle_dom_array_at(parser, pt0, 0, &lon_idx) == 0);
    double lon = 0.0;
    assert(rattle_dom_as_f64(parser, lon_idx, &lon) == 0);
    assert(fabs(lon - (-65.613616999999977)) < 1e-13);
    free(can);

    rattle_dom_parser_free(parser);
    printf("C FFI DOM test PASSED (screen_name=ayuu0123, canada lon=%.15f)\n", lon);
    return 0;
}
