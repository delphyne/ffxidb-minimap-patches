/* Smoke test for ffxidb_rs.dll in a real 32-bit Windows process (Wine or
 * Windows): the DLL loads with every import resolvable, exports the entry
 * point under its undecorated name, enforces the API version, and the
 * `load_element` slot walks a TinyXML-shaped tree correctly through the
 * stdcall ABI. Nothing here needs the game. Built and run by
 * tools/smoke_test.sh. */
#include <windows.h>
#include <stdio.h>
#include <string.h>

/* keep in step with patch/rs_api.inc (RS_API_VERSION, slot count) */
#define API_VERSION 4
#define API_SLOTS 14

typedef void *(__cdecl *api_fn)(unsigned version);
typedef void (__stdcall *init_fn)(unsigned base);
typedef unsigned (__stdcall *load_fn)(unsigned elem);

/* TinyXML node layout (rust/src/offsets.rs, `tixml`) */
#define N_TYPE 0x14
#define N_FIRST 0x18
#define N_VALUE 0x20
#define N_NEXT 0x3c

static void set_str(unsigned char *node, const char *s) {
    memcpy(node + N_VALUE, s, strlen(s));
    *(unsigned *)(node + N_VALUE + 0x10) = (unsigned)strlen(s);
    *(unsigned *)(node + N_VALUE + 0x14) = 15;
}

int main(void) {
    wchar_t path[MAX_PATH];
    GetModuleFileNameW(NULL, path, MAX_PATH);
    wchar_t *bs = wcsrchr(path, L'\\');
    wcscpy(bs + 1, L"ffxidb_rs.dll");
    HMODULE m = LoadLibraryW(path);
    if (!m) { printf("FAIL: LoadLibraryW error %lu\n", GetLastError()); return 1; }
    api_fn api = (api_fn)GetProcAddress(m, "ffxidb_rs_api");
    if (!api) { printf("FAIL: no undecorated export ffxidb_rs_api\n"); return 1; }
    if (api(99) != NULL) { printf("FAIL: version 99 accepted\n"); return 1; }
    unsigned *tab = (unsigned *)api(API_VERSION);
    if (!tab) { printf("FAIL: version %u rejected\n", API_VERSION); return 1; }
    for (int i = 0; i < API_SLOTS; i++)
        if (!tab[i]) { printf("FAIL: slot %d is null\n", i); return 1; }
    /* init with an image that is not FFXIDB.dll: the stock routines do not
     * resolve, which must disable the features, not crash (load_element
     * below reads plain memory and still runs) */
    ((init_fn)tab[0])((unsigned)GetModuleHandleW(NULL));

    static unsigned char coords[0x8c], enabled[0x8c], text[0x44], other[0x8c];
    *(unsigned *)(coords + N_TYPE) = 1; set_str(coords, "Coords");
    *(unsigned *)(coords + N_FIRST) = (unsigned)enabled;
    *(unsigned *)(enabled + N_TYPE) = 1; set_str(enabled, "Enabled");
    *(unsigned *)(enabled + N_FIRST) = (unsigned)text;
    *(unsigned *)(text + N_TYPE) = 4; set_str(text, "true");
    *(unsigned *)(other + N_TYPE) = 1; set_str(other, "ShowPC");
    load_fn load = (load_fn)tab[7]; /* RS_LOAD_ELEM */
    unsigned r1 = load((unsigned)coords), r2 = load((unsigned)other);
    if (r1 != 1 || r2 != 0) { printf("FAIL: load_element -> %u %u\n", r1, r2); return 1; }
    /* the stack must be intact after stdcall slots (callee cleans) */
    printf("OK: ffxidb_rs.dll loads, api v%u, load_element consumes <Coords>=%u and leaves <ShowPC>=%u\n", API_VERSION, r1, r2);
    return 0;
}
