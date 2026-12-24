// Windows experiment. The OS opens an ordinary PE, including on a compact volume.
// The signed image, helper, shaders and notices stay together under program/.
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <strsafe.h>
#include <wchar.h>

int WINAPI wWinMain(HINSTANCE app, HINSTANCE prev, PWSTR tail, int show) {
    (void)app;
    (void)prev;
    (void)tail;
    (void)show;
    static WCHAR image[32768], args[32768];
    DWORD n = GetModuleFileNameW(NULL, image, ARRAYSIZE(image));
    if (!n || n >= ARRAYSIZE(image)) return ERROR_BAD_PATHNAME;
    WCHAR *last = wcsrchr(image, L'\\');
    if (!last || FAILED(StringCchCopyW(last + 1, ARRAYSIZE(image) - (last + 1 - image),
                                       L"program\\bae.exe")) ||
        FAILED(StringCchCopyW(args, ARRAYSIZE(args), GetCommandLineW()))) {
        return ERROR_BAD_PATHNAME;
    }

    STARTUPINFOW si = {0};
    PROCESS_INFORMATION child = {0};
    si.cb = sizeof(si);
    GetStartupInfoW(&si);
    if (!CreateProcessW(image, args, NULL, NULL, TRUE, 0, NULL, NULL, &si, &child)) {
        return (int)GetLastError();
    }
    CloseHandle(child.hThread);
    DWORD code;
    if (WaitForSingleObject(child.hProcess, INFINITE) != WAIT_OBJECT_0 ||
        !GetExitCodeProcess(child.hProcess, &code)) {
        code = GetLastError();
    }
    CloseHandle(child.hProcess);
    return (int)code;
}
