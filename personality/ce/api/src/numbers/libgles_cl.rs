//! `libgles_cl.dll`: OpenGL ES 1.0 Common-Lite and its EGL.
//!
//! The names are the published headers'. The numbers are the order of the
//! names, 1 to 102; no published list has them, so they were read from the
//! export table of the library on the contributor's own X51v (three ROM
//! versions, all the same), as interface facts for the programs that import
//! by them (docs/CLEANROOM.md 4). Nothing else of that file was used.

/// (name, number).
#[rustfmt::skip]
pub const LIBGLES_CL: &[(&str, u16)] = &[
    ("eglChooseConfig",1), ("eglCopyBuffers",2), ("eglCreateContext",3),
    ("eglCreatePbufferSurface",4), ("eglCreatePixmapSurface",5), ("eglCreateWindowSurface",6),
    ("eglDestroyContext",7), ("eglDestroySurface",8), ("eglGetConfigAttrib",9),
    ("eglGetConfigs",10), ("eglGetCurrentContext",11), ("eglGetCurrentDisplay",12),
    ("eglGetCurrentSurface",13), ("eglGetDisplay",14), ("eglGetError",15), ("eglGetProcAddress",16),
    ("eglInitialize",17), ("eglMakeCurrent",18), ("eglQueryContext",19), ("eglQueryString",20),
    ("eglQuerySurface",21), ("eglSwapBuffers",22), ("eglTerminate",23), ("eglWaitGL",24),
    ("eglWaitNative",25), ("glActiveTexture",26), ("glAlphaFuncx",27), ("glBindTexture",28),
    ("glBlendFunc",29), ("glClear",30), ("glClearColorx",31), ("glClearDepthx",32),
    ("glClearStencil",33), ("glClientActiveTexture",34), ("glColor4x",35), ("glColorMask",36),
    ("glColorPointer",37), ("glCompressedTexImage2D",38), ("glCompressedTexSubImage2D",39),
    ("glCopyTexImage2D",40), ("glCopyTexSubImage2D",41), ("glCullFace",42), ("glDeleteTextures",43),
    ("glDepthFunc",44), ("glDepthMask",45), ("glDepthRangex",46), ("glDisable",47),
    ("glDisableClientState",48), ("glDrawArrays",49), ("glDrawElements",50), ("glEnable",51),
    ("glEnableClientState",52), ("glFinish",53), ("glFlush",54), ("glFogx",55), ("glFogxv",56),
    ("glFrontFace",57), ("glFrustumx",58), ("glGenTextures",59), ("glGetError",60),
    ("glGetIntegerv",61), ("glGetString",62), ("glHint",63), ("glLightModelx",64),
    ("glLightModelxv",65), ("glLightx",66), ("glLightxv",67), ("glLineWidthx",68),
    ("glLoadIdentity",69), ("glLoadMatrixx",70), ("glLogicOp",71), ("glMaterialx",72),
    ("glMaterialxv",73), ("glMatrixMode",74), ("glMultMatrixx",75), ("glMultiTexCoord4x",76),
    ("glNormal3x",77), ("glNormalPointer",78), ("glOrthox",79), ("glPixelStorei",80),
    ("glPointSizex",81), ("glPolygonOffsetx",82), ("glPopMatrix",83), ("glPushMatrix",84),
    ("glReadPixels",85), ("glRotatex",86), ("glSampleCoveragex",87), ("glScalex",88),
    ("glScissor",89), ("glShadeModel",90), ("glStencilFunc",91), ("glStencilMask",92),
    ("glStencilOp",93), ("glTexCoordPointer",94), ("glTexEnvx",95), ("glTexEnvxv",96),
    ("glTexImage2D",97), ("glTexParameterx",98), ("glTexSubImage2D",99), ("glTranslatex",100),
    ("glVertexPointer",101), ("glViewport",102),
];
