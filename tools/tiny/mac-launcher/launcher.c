/* The program people start. BAE itself is in here, packed; the first start (and the first of
 * each version) unpacks it into the cache folder, every start opens it from there as a library
 * in this very process, so that the bundle, the process and its arguments are what they were.
 *
 * What goes wrong is said in a window as well as on standard error: there is nothing else yet
 * that could. */
#include <CommonCrypto/CommonDigest.h>
#include <CoreFoundation/CoreFoundation.h>
#include <compression.h>
#include <dirent.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <libkern/OSByteOrder.h>
#include <mach-o/dyld.h>
#include <mach-o/getsect.h>
#include <mach-o/loader.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

/* Written by pack.py. */
struct body {
    char name[24];      /* the program's file name */
    uint64_t at, size;  /* in what the pack unpacks to; without the signature */
    uint64_t main;      /* from the start of the program */
    uint64_t code, code_size, code_address;
    uint64_t text_size; /* the first segment, for the signature */
};
struct pack {
    char id[24];
    uint64_t packed, unpacked, count;
    struct body bodies[4];
    uint8_t data[];
};

extern const struct mach_header_64 _mh_execute_header;

static _Noreturn void fail(const char *what, const char *why) {
    char text[1200];
    snprintf(text, sizeof text, "%s: %s", what, why ? why : strerror(errno));
    fprintf(stderr, "BAE: %s\n", text);
    if (isatty(2) == 0 && getenv("BAE_QUIET_LAUNCH") == NULL) {
        CFStringRef s = CFStringCreateWithCString(NULL, text, kCFStringEncodingUTF8);
        CFUserNotificationDisplayAlert(0, kCFUserNotificationStopAlertLevel, NULL, NULL, NULL, CFSTR("BAE"), s, NULL, NULL, NULL, NULL);
    }
    exit(70);
}

/* An ARM64 instruction, highest byte first, with the distance of calls and of page addresses
 * counted from the start: back to what the processor wants. */
static void unfilter(uint8_t *code, uint64_t size, uint64_t address) {
    uint32_t *w = (uint32_t *)code;
    for (uint64_t i = 0; i < size / 4; i++) {
        uint32_t v = OSSwapInt32(w[i]);
        uint64_t pc = address + 4 * i;
        if (v >> 26 == 0x25) {
            v = 0x94000000 | ((v - (uint32_t)(pc >> 2)) & 0x3FFFFFF);
        } else if ((v & 0x9F000000) == 0x90000000) {
            uint32_t page = (((v >> 29) & 3) | ((v >> 3) & 0x1FFFFC)) - (uint32_t)(pc >> 12);
            v = (v & 0x9000001F) | (page & 3) << 29 | (page & 0x1FFFFC) << 3;
        }
        w[i] = v;
    }
}

enum { PAGE_BITS = 14 };

static uint32_t put32(uint8_t *at, uint32_t v) {
    OSWriteBigInt32(at, 0, v);
    return v;
}

/* The signature every program on this processor must have, without an identity ("ad hoc"), as
 * the linker makes it: a hash of each page. Its size is what the body's header says. */
static size_t sign(const uint8_t *body, uint64_t size, uint64_t text_size, uint8_t *out) {
    static const char ident[] = "bae";
    uint32_t pages = (uint32_t)((size + (1 << PAGE_BITS) - 1) >> PAGE_BITS);
    uint32_t hashes = 88 + sizeof ident, length = hashes + 32 * pages;
    uint8_t *cd = out + 20;
    memset(out, 0, 20 + hashes);
    put32(out, 0xFADE0CC0), put32(out + 4, 20 + length), put32(out + 8, 1), put32(out + 16, 20);
    put32(cd, 0xFADE0C02), put32(cd + 4, length), put32(cd + 8, 0x20400), put32(cd + 12, 0x20002);
    put32(cd + 16, hashes), put32(cd + 20, 88), put32(cd + 28, pages), put32(cd + 32, (uint32_t)size);
    cd[36] = 32, cd[37] = 2, cd[39] = PAGE_BITS;
    OSWriteBigInt64(cd, 72, text_size);
    memcpy(cd + 88, ident, sizeof ident);
    for (uint32_t i = 0; i < pages; i++) {
        uint64_t at = (uint64_t)i << PAGE_BITS, left = size - at;
        CC_SHA256(body + at, (CC_LONG)(left < 1 << PAGE_BITS ? left : 1 << PAGE_BITS), cd + hashes + 32 * i);
    }
    return 20 + length;
}

static int make_folders(char *path) {
    for (char *p = path + 1; *p; p++)
        if (*p == '/') {
            *p = 0;
            mkdir(path, 0755);
            *p = '/';
        }
    return mkdir(path, 0755) == 0 || errno == EEXIST ? 0 : -1;
}

/* Everything in the pack into `folder`, each under its name only once it is whole. */
static int unpack(const struct pack *pack, char *folder) {
    if (make_folders(folder)) return -1;
    uint8_t *all = malloc(pack->unpacked);
    if (!all) return -1;
    if (compression_decode_buffer(all, pack->unpacked, pack->data, pack->packed, NULL, COMPRESSION_LZMA) != pack->unpacked)
        fail("The program is damaged, install it again", "unpacking");
    int bad = 0;
    for (uint64_t i = 0; i < pack->count && !bad; i++) {
        const struct body *b = &pack->bodies[i];
        uint8_t *body = all + b->at;
        unfilter(body + b->code, b->code_size, b->code_address);
        uint8_t *signature = malloc(4096 + b->size / 256);
        size_t signed_size = sign(body, b->size, b->text_size, signature);
        char temporary[1200], path[1200];
        snprintf(temporary, sizeof temporary, "%s/%s.%d", folder, b->name, getpid());
        snprintf(path, sizeof path, "%s/%s", folder, b->name);
        int f = open(temporary, O_CREAT | O_TRUNC | O_WRONLY, 0755);
        bad = f < 0 || write(f, body, b->size) != (ssize_t)b->size || write(f, signature, signed_size) != (ssize_t)signed_size;
        if (f >= 0) bad |= close(f);
        bad = bad || rename(temporary, path);
        if (bad) unlink(temporary);
        free(signature);
    }
    free(all);
    return bad ? -1 : 0;
}

/* The bodies of other versions: gone (one that is running keeps its file until it ends). */
static void tidy(const char *programs, const char *id) {
    DIR *d = opendir(programs);
    if (!d) return;
    for (struct dirent *e; (e = readdir(d));) {
        if (e->d_name[0] == '.' || strcmp(e->d_name, id) == 0) continue;
        char folder[1200], path[2400];
        snprintf(folder, sizeof folder, "%s/%s", programs, e->d_name);
        DIR *in = opendir(folder);
        if (!in) continue;
        for (struct dirent *f; (f = readdir(in));)
            if (f->d_type == DT_REG) snprintf(path, sizeof path, "%s/%s", folder, f->d_name), unlink(path);
        closedir(in);
        rmdir(folder);
    }
    closedir(d);
}

int main(int argc, char **argv, char **envp) {
    unsigned long length;
    const struct pack *pack = (const void *)getsectiondata(&_mh_execute_header, "__TEXT", "__bae", &length);
    if (!pack) fail("The program is damaged, install it again", "no contents");
    char me[1024];
    uint32_t size = sizeof me;
    if (_NSGetExecutablePath(me, &size)) fail("Cannot start", "the path is too long");
    const char *name = strrchr(me, '/') ? strrchr(me, '/') + 1 : me;
    const struct body *body = &pack->bodies[0];
    for (uint64_t i = 1; i < pack->count; i++)
        if (strcmp(pack->bodies[i].name, name) == 0) body = &pack->bodies[i];

    /* Where BAE keeps its caches (bae-platform dirs.rs); without a home folder, or when that
     * cannot be written, the system's own temporary folder of this user. */
    char programs[900], folder[960], path[1200];
    const char *root = getenv("BAE_HOME"), *home = getenv("HOME");
    void *open = NULL;
    for (int attempt = root && *root ? 0 : 1; attempt < 3 && !open; attempt++) {
        if (attempt == 0) snprintf(programs, sizeof programs, "%s/cache/program", root);
        else if (attempt == 1) {
            if (!home || !*home) continue;
            snprintf(programs, sizeof programs, "%s/Library/Caches/BAE/program", home);
        } else if (confstr(_CS_DARWIN_USER_CACHE_DIR, programs, 700) == 0) break;
        else strcat(programs, "BAE/program");
        snprintf(folder, sizeof folder, "%s/%s", programs, pack->id);
        snprintf(path, sizeof path, "%s/%s", folder, body->name);
        open = dlopen(path, RTLD_NOW | RTLD_LOCAL);
        if (!open && unpack(pack, folder) == 0) {
            tidy(programs, pack->id);
            open = dlopen(path, RTLD_NOW | RTLD_LOCAL);
        }
    }
    if (!open) fail("Cannot start", dlerror());
    for (uint32_t i = _dyld_image_count(); i-- > 0;) {
        const char *image = _dyld_get_image_name(i);
        const char *file = image ? strrchr(image, '/') : NULL;
        if (file && strcmp(file + 1, body->name) == 0 && strstr(image, pack->id)) {
            int (*start)(int, char **, char **) = (void *)((const uint8_t *)_dyld_get_image_header(i) + body->main);
            return start(argc, argv, envp);
        }
    }
    fail("Cannot start", "the program is not where it was opened");
}
