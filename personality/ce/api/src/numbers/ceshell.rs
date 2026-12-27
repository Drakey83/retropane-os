//! `ceshell.dll`: Explorer's functions.
//!
//! Names and numbers as mingw-w64 publishes them (`mingw-w64-crt/libce/ceshell.def`,
//! v3.x): facts, listed again here, sorted by name in byte order. Not from
//! Microsoft's files (docs/CLEANROOM.md 3; docs/research/legacy-layer.md 4).

/// (name, number).
#[rustfmt::skip]
pub const CESHELL: &[(&str, u16)] = &[
    ("?DLL_SHGetSpecialFolderPath@@YAHPAUHWND__@@PAGHH@Z",76),
    ("?DLL_SHRemoveFontResource@@YAHPBGI@Z",24),("?PathIsRestrictedEx@@YAHPBGH@Z",81),
    ("DLL_SHGetFileInfo",13),("DoDragDrop",6),("Host_CheckStack",57),("Host_Exec",59),
    ("Host_FindBigDaddy",54),("Host_MaxWindow",55),("Host_MessageBox",58),("Host_OpenPositionDB",56),
    ("Host_ShortcutGetArgs",60),("Host_ShortcutRemoveArgs",61),("Host_ShowFileError",53),
    ("ILConcatenate",67),("ILCopy",68),("ILFree",66),("ILGetFileSystemPidlData",71),
    ("ILIsFileSystemPidl",62),("ILIsGUIDPidl",64),("ILIsNameSpacePidl",63),("ILIsPidl",65),
    ("ILIsRemovableDevice",69),("ILRealPathFromPidl",70),("PathCompactPath",34),
    ("PathCompactSlashes",33),("PathFileExists",41),("PathFindExtension",30),("PathFindFileName",31),
    ("PathFindRootDevice",83),("PathGetArgs",45),("PathGetAssociation",36),("PathIsDirectory",35),
    ("PathIsExe",37),("PathIsExtension",39),("PathIsGUID",50),("PathIsLink",38),
    ("PathIsRemovableDevice",51),("PathIsRestricted",52),("PathIsValidFileName",26),
    ("PathIsValidPath",27),("PathMakePretty",40),("PathMakeUniqueName",49),("PathMatchSpec",48),
    ("PathRemoveArgs",44),("PathRemoveBlanks",28),("PathRemoveExtension",42),("PathRemoveFileSpec",43),
    ("PathRemoveQuotes",47),("PathRemoveQuotesAndArgs",46),("PathRemoveTrailingSlashes",29),
    ("PathStripPath",32),("RegisterDragDrop",7),("RevokeDragDrop",8),("SHAddToRecentDocs",19),
    ("SHCanonicalizePath",80),("SHCenterWindow",82),("SHCreateShortcut",17),("SHFileOperationW",14),
    ("SHFlushCache",22),("SHGetCEString",77),("SHGetDesktopFolder",9),("SHGetDocumentsFolder",75),
    ("SHGetMalloc",12),("SHGetPathFromIDList",11),("SHGetShortcutTarget",18),
    ("SHGetSpecialFolderLocation",10),("SHIsFileOperationRestricted",25),
    ("SHIsFileOperationRestrictedEx",79),("SHIsRestrictedProcess",74),("SHLoadDIBitmap",16),
    ("SHLoadDIBitmapBrush",15),("SHRegQuerySZ",20),("SHRegQuerySZEx",21),("SHRemoveFontResource",23),
    ("SHSetSystemEUDCFont",5),("SHUnpackDirID",78),
];
