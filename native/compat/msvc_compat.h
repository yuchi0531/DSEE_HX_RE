/* Linux/ELF shim for the Windows-built upstream sources.
 * The vendored C was compiled with MinGW; only __declspec(dllexport) is
 * Windows-specific and it is meaningless for a static archive. */
#ifndef DSEE_MSVC_COMPAT_H
#define DSEE_MSVC_COMPAT_H
#ifndef _WIN32
#define __declspec(x)
#endif
#endif
