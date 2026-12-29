// A WAV file's sound through Windows' own Windows Media Audio encoders, for
// test songs of ours: wma_encode in.wav out.wma pro|lossless|voice [n]
// With no output it lists the kinds the encoder makes at the WAV's rate.
//   cl /EHsc /O2 wma_encode.cpp mfplat.lib mfreadwrite.lib mfuuid.lib mf.lib ole32.lib
#include <windows.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mferror.h>
#include <wmcodecdsp.h>
#include <propsys.h>
#include <stdio.h>
#include <string>
#define OK(x) do { HRESULT h_ = (x); if (FAILED(h_)) { printf("%s: %08lx\n", #x, h_); return 1; } } while (0)

int wmain(int n, wchar_t **a) {
    if (n < 4) return 2;
    std::wstring kind = a[3];
    GUID sub = kind == L"lossless" ? MFAudioFormat_WMAudio_Lossless
             : kind == L"voice" ? MFAudioFormat_MSP1 : MFAudioFormat_WMAudioV9;
    OK(CoInitializeEx(0, COINIT_MULTITHREADED));
    OK(MFStartup(MF_VERSION));
    IMFSourceReader *in; OK(MFCreateSourceReaderFromURL(a[1], 0, &in));
    IMFMediaType *pcm; OK(in->GetNativeMediaType(0, 0, &pcm));
    UINT32 rate = 0, ch = 0;
    pcm->GetUINT32(MF_MT_AUDIO_SAMPLES_PER_SECOND, &rate);
    pcm->GetUINT32(MF_MT_AUDIO_NUM_CHANNELS, &ch);
    IMFCollection *all; OK(MFCreateCollection(&all));
    IPropertyStore *how = 0;
    if (kind == L"lossless") {
        // Offered only once a rate that varies, at full quality, is asked for.
        IMFTransform *t;
        OK(CoCreateInstance(__uuidof(CWMAEncMediaObject), 0, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&t)));
        OK(PSCreateMemoryPropertyStore(IID_PPV_ARGS(&how)));
        IPropertyStore *own; OK(t->QueryInterface(IID_PPV_ARGS(&own)));
        PROPVARIANT v; PropVariantInit(&v);
        v.vt = VT_BOOL; v.boolVal = VARIANT_TRUE;
        OK(own->SetValue(MFPKEY_VBRENABLED, v)); how->SetValue(MFPKEY_VBRENABLED, v);
        v.vt = VT_UI4; v.ulVal = 100;
        OK(own->SetValue(MFPKEY_DESIRED_VBRQUALITY, v)); how->SetValue(MFPKEY_DESIRED_VBRQUALITY, v);
        OK(t->SetInputType(0, pcm, 0));
        for (DWORD i = 0;; i++) {
            IMFMediaType *o; if (FAILED(t->GetOutputAvailableType(0, i, &o))) break;
            GUID g; o->GetGUID(MF_MT_SUBTYPE, &g);
            if (g == sub) all->AddElement(o);
        }
    } else {
        all->Release();
        OK(MFTranscodeGetAudioOutputAvailableTypes(sub, MFT_ENUM_FLAG_ALL, 0, &all));
    }
    DWORD count = 0; all->GetElementCount(&count);
    IMFMediaType *pick = 0;
    int want = n > 4 ? _wtoi(a[4]) : 0, k = 0;
    for (DWORD i = 0; i < count; i++) {
        IUnknown *u; all->GetElement(i, &u);
        IMFMediaType *t; u->QueryInterface(IID_PPV_ARGS(&t));
        UINT32 r = 0, c = 0, b = 0, s = 0, d = 0;
        t->GetUINT32(MF_MT_AUDIO_SAMPLES_PER_SECOND, &r);
        t->GetUINT32(MF_MT_AUDIO_NUM_CHANNELS, &c);
        t->GetUINT32(MF_MT_AUDIO_AVG_BYTES_PER_SECOND, &b);
        t->GetUINT32(MF_MT_AUDIO_BLOCK_ALIGNMENT, &s);
        t->GetUINT32(MF_MT_AUDIO_BITS_PER_SAMPLE, &d);
        UINT8 *set = 0; UINT32 len = 0;
        t->GetAllocatedBlob(MF_MT_USER_DATA, &set, &len);
        if (r != rate || c != ch) continue;
        printf("%d%s: %u Hz %u ch %u B/s block %u bits %u setup", k, k == want ? "*" : "", r, c, b, s, d);
        for (UINT32 j = 0; j < len; j++) printf(" %02x", set[j]);
        printf("\n");
        if (k++ == want) pick = t;
    }
    if (!wcscmp(a[2], L"-")) return 0;
    if (!pick) { printf("no such kind\n"); return 1; }
    IMFSinkWriter *out; OK(MFCreateSinkWriterFromURL(a[2], 0, 0, &out));
    DWORD s; OK(out->AddStream(pick, &s));
    IMFAttributes *set = 0;
    if (how) { MFCreateAttributes(&set, 1); set->SetUnknown(MF_SINK_WRITER_ENCODER_CONFIG, how); }
    OK(out->SetInputMediaType(s, pcm, set));
    OK(out->BeginWriting());
    for (;;) {
        DWORD f = 0; LONGLONG at = 0; IMFSample *x = 0;
        OK(in->ReadSample(0, 0, 0, &f, &at, &x));
        if (x) { OK(out->WriteSample(s, x)); x->Release(); }
        if (f & MF_SOURCE_READERF_ENDOFSTREAM) break;
    }
    OK(out->Finalize());
    return 0;
}
