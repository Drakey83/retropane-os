// wmv_decode <in.wmv> <out.yuv>: a film's pictures as Windows' own decoder
// makes them, as I420, for tools/video/compare_wmv9.py, which looks for it in
// target/wmv/made. From Visual Studio's x64 prompt:
//
//     cl /O2 /EHsc /std:c++17 /Fe:target\wmv\made\wmv_decode.exe tools\video\wmv_decode.cpp
//        ole32.lib mfplat.lib mfuuid.lib mfreadwrite.lib

#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>

#include <cstdio>
#include <cstdlib>
#include <vector>

static void must(HRESULT r, const char* what) {
    if (FAILED(r)) {
        fprintf(stderr, "%s: %08lx\n", what, (unsigned long)r);
        exit(1);
    }
}

int wmain(int argc, wchar_t** argv) {
    if (argc != 3) return 2;
    must(CoInitializeEx(nullptr, COINIT_MULTITHREADED), "COM");
    must(MFStartup(MF_VERSION), "Media Foundation");
    IMFSourceReader* reader;
    must(MFCreateSourceReaderFromURL(argv[1], nullptr, &reader), "the film");
    const DWORD video = MF_SOURCE_READER_FIRST_VIDEO_STREAM;
    IMFMediaType *want, *got;
    must(MFCreateMediaType(&want), "a type");
    want->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Video);
    bool planar = true;
    want->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_YV12);
    if (FAILED(reader->SetCurrentMediaType(video, nullptr, want))) {
        planar = false;
        want->SetGUID(MF_MT_SUBTYPE, MFVideoFormat_NV12);
        must(reader->SetCurrentMediaType(video, nullptr, want), "its pictures' form");
    }
    must(reader->GetCurrentMediaType(video, &got), "the type made");
    UINT32 w, h;
    must(MFGetAttributeSize(got, MF_MT_FRAME_SIZE, &w, &h), "the size");
    FILE* to = _wfopen(argv[2], L"wb");
    if (!to) must(E_FAIL, "the output");
    UINT32 pictures = 0;
    DWORD most = 0;
    for (;;) {
        DWORD flags;
        IMFSample* s;
        must(reader->ReadSample(video, 0, nullptr, &flags, nullptr, &s), "a picture");
        if (flags & MF_SOURCE_READERF_ENDOFSTREAM) break;
        if (!s) continue;
        IMFMediaBuffer* b;
        BYTE* p;
        DWORD n;
        must(s->ConvertToContiguousBuffer(&b), "its bytes");
        must(b->Lock(&p, nullptr, &n), "its bytes");
        most = n;
        const UINT32 cw = (w + 1) / 2, ch = (h + 1) / 2;
        if (n < w * h + 2 * cw * ch) must(E_FAIL, "a short picture");
        fwrite(p, 1, w * h, to);
        const BYTE* c = p + w * h;
        std::vector<BYTE> plane(cw * ch);
        for (int k = 0; k < 2; k++) {
            for (UINT32 i = 0; i < cw * ch; i++)
                plane[i] = planar ? c[(1 - k) * cw * ch + i] : c[2 * i + k];
            fwrite(plane.data(), 1, plane.size(), to);
        }
        b->Unlock();
        b->Release();
        s->Release();
        pictures++;
    }
    fclose(to);
    fprintf(stderr, "%u pictures, %u x %u, %lu bytes, %s\n", pictures, w, h, most, planar ? "YV12" : "NV12");
    return 0;
}
