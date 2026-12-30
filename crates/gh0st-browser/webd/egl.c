/* An EGL with a display and nothing behind it. WebKit asks for one at start
   even when it draws on the CPU, and Mesa's brings LLVM with it: 70 MB. No
   context can be made here, so WebKit stays on the CPU. */
#include <string.h>

typedef void *P;
#define API __attribute__((visibility("default")))

static int display;

API const char *eglQueryString(P d, int name)
{
    switch (name) {
    case 0x3053: return "gh0st";     /* EGL_VENDOR */
    case 0x3054: return "1.5";       /* EGL_VERSION */
    case 0x308D: return "OpenGL_ES"; /* EGL_CLIENT_APIS */
    case 0x3055:                     /* EGL_EXTENSIONS */
        return d ? "EGL_KHR_surfaceless_context"
                 : "EGL_EXT_client_extensions EGL_EXT_platform_base EGL_MESA_platform_surfaceless";
    }
    return "";
}
API P eglGetDisplay(P n) { (void)n; return &display; }
API P eglGetPlatformDisplay(unsigned p, P n, const long *a) { (void)p, (void)n, (void)a; return &display; }
API P eglGetPlatformDisplayEXT(unsigned p, P n, const int *a) { (void)p, (void)n, (void)a; return &display; }
API unsigned eglInitialize(P d, int *major, int *minor)
{
    (void)d;
    if (major) *major = 1;
    if (minor) *minor = 5;
    return 1;
}
API unsigned eglTerminate(P d) { (void)d; return 1; }
API int eglGetError(void) { return 0x3000; } /* EGL_SUCCESS */
API unsigned eglBindAPI(unsigned a) { (void)a; return 1; }
API unsigned eglQueryAPI(void) { return 0x30A0; } /* EGL_OPENGL_ES_API */
API unsigned eglReleaseThread(void) { return 1; }
API unsigned eglChooseConfig(P d, const int *a, P *c, int size, int *n)
{
    (void)d, (void)a, (void)c, (void)size;
    if (n) *n = 0;
    return 1;
}
API unsigned eglGetConfigs(P d, P *c, int size, int *n) { return eglChooseConfig(d, 0, c, size, n); }

#define NONE(f) API P f(void) { return 0; }
NONE(eglCreateContext) NONE(eglDestroyContext) NONE(eglMakeCurrent) NONE(eglGetCurrentContext)
NONE(eglGetCurrentDisplay) NONE(eglGetCurrentSurface) NONE(eglCreateWindowSurface)
NONE(eglCreatePbufferSurface) NONE(eglCreatePixmapSurface) NONE(eglDestroySurface)
NONE(eglQuerySurface) NONE(eglSwapBuffers) NONE(eglSwapInterval) NONE(eglGetConfigAttrib)
NONE(eglQueryContext) NONE(eglSurfaceAttrib) NONE(eglWaitGL) NONE(eglWaitNative)
NONE(eglWaitClient) NONE(eglBindTexImage) NONE(eglReleaseTexImage) NONE(eglCopyBuffers)
NONE(eglCreateImage) NONE(eglDestroyImage) NONE(eglCreateSync) NONE(eglDestroySync)
NONE(eglClientWaitSync) NONE(eglWaitSync) NONE(eglGetSyncAttrib)
NONE(eglCreatePlatformWindowSurface) NONE(eglCreatePlatformPixmapSurface)
NONE(eglCreatePbufferFromClientBuffer)

API P eglGetProcAddress(const char *n)
{
    if (!strcmp(n, "eglGetPlatformDisplayEXT")) return (P)eglGetPlatformDisplayEXT;
    if (!strcmp(n, "eglGetPlatformDisplay")) return (P)eglGetPlatformDisplay;
    return 0;
}
