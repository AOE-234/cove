/* Stands in for a Mac command the tests call: pdftk.exe runs pdftk.py beside it
   with the same words, and gives back what it gave. */
#include <windows.h>
#include <wchar.h>

int wmain(void) {
    static wchar_t self[4096], line[32768];
    GetModuleFileNameW(NULL, self, 4096);
    wchar_t *dot = wcsrchr(self, L'.');
    if (dot) *dot = 0;
    /* The words after the program's own name, exactly as they were given. */
    const wchar_t *rest = GetCommandLineW();
    if (*rest == L'"') {
        rest = wcschr(rest + 1, L'"');
        rest = rest ? rest + 1 : L"";
    } else {
        while (*rest && *rest != L' ') rest++;
    }
    _snwprintf(line, 32767, L"python -I \"%ls.py\"%ls", self, rest);
    STARTUPINFOW start = {.cb = sizeof start};
    GetStartupInfoW(&start);
    PROCESS_INFORMATION child;
    if (!CreateProcessW(NULL, line, NULL, NULL, TRUE, 0, NULL, NULL, &start, &child)) return 127;
    WaitForSingleObject(child.hProcess, INFINITE);
    DWORD code = 1;
    GetExitCodeProcess(child.hProcess, &code);
    return (int)code;
}
