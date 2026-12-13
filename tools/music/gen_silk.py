"""Writes kernel/opus/src/silk_tables.rs: SILK's fixed tables, as RFC 6716
prints them (its Tables 4 to 53, read from the RFC's text), each turned into
the form the decoder reads (inverse CDFs, packed selections) and then found,
byte for byte, in the FFmpeg build the owner allowed as a reference (its
libopus copy): a table is written only when the standard and libopus agree.

Run: python -I tools/music/gen_silk.py <path to ffmpeg.exe>
"""

import re
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# RFC 6716's PDFs (each over 256), table by table.
PDF = {
    "lbrr2": [0, 53, 53, 150],
    "lbrr3": [0, 41, 20, 29, 41, 15, 28, 82],
    "stereo1": [7, 2, 1, 1, 1, 10, 24, 8, 1, 1, 3, 23, 92, 23, 3, 1, 1, 8, 24, 10, 1, 1, 1, 2, 7],
    "uniform3": [85, 86, 85],
    "uniform5": [51, 51, 52, 51, 51],
    "mid_only": [192, 64],
    "type_inactive": [26, 230, 0, 0, 0, 0],
    "type_active": [0, 0, 24, 74, 148, 10],
    "gain_inactive": [32, 112, 68, 29, 12, 1, 1, 1],
    "gain_unvoiced": [2, 17, 45, 60, 62, 47, 19, 4],
    "gain_voiced": [1, 3, 26, 71, 94, 50, 9, 2],
    "uniform8": [32] * 8,
    "delta_gain": [6, 5, 11, 31, 132, 21, 8, 4, 3, 2, 2, 2] + [1] * 29,
    "nlsf1_nb_unvoiced": [44, 34, 30, 19, 21, 12, 11, 3, 3, 2, 16, 2, 2, 1, 5, 2, 1, 3, 3, 1, 1, 2, 2, 2, 3, 1, 9, 9, 2, 7, 2, 1],
    "nlsf1_nb_voiced": [1, 10, 1, 8, 3, 8, 8, 14, 13, 14, 1, 14, 12, 13, 11, 11, 12, 11, 10, 10, 11, 8, 9, 8, 7, 8, 1, 1, 6, 1, 6, 5],
    "nlsf1_wb_unvoiced": [31, 21, 3, 17, 1, 8, 17, 4, 1, 18, 16, 4, 2, 3, 1, 10, 1, 3, 16, 11, 16, 2, 2, 3, 2, 11, 1, 4, 9, 8, 7, 3],
    "nlsf1_wb_voiced": [1, 4, 16, 5, 18, 11, 5, 14, 15, 1, 3, 12, 13, 14, 14, 6, 14, 12, 2, 6, 1, 12, 12, 11, 10, 3, 10, 5, 1, 1, 1, 3],
    "nlsf_ext": [156, 60, 24, 9, 4, 2, 1],
    "interp": [13, 22, 29, 11, 181],
    "lag_high": [3, 3, 6, 11, 21, 30, 32, 19, 11, 10, 12, 13, 13, 12, 11, 9, 8, 7, 6, 4, 2, 2, 2, 1, 1, 1, 1, 1, 1, 1, 1, 1],
    "uniform4": [64] * 4,
    "uniform6": [43, 42, 43, 43, 42, 43],
    "lag_delta": [46, 2, 2, 3, 4, 6, 10, 15, 26, 38, 30, 22, 15, 10, 7, 6, 4, 4, 2, 2, 2],
    "contour_nb10": [143, 50, 63],
    "contour_nb20": [68, 12, 21, 17, 19, 22, 30, 24, 17, 16, 10],
    "contour_10": [91, 46, 39, 19, 14, 12, 8, 7, 6, 5, 5, 4],
    "contour_20": [33, 22, 18, 16, 15, 14, 14, 13, 13, 10, 9, 9, 8, 6, 6, 6, 5, 4, 4, 4, 3, 3, 3, 2, 2, 2, 2, 2, 2, 2, 1, 1, 1, 1],
    "periodicity": [77, 80, 99],
    "ltp0": [185, 15, 13, 13, 9, 9, 6, 6],
    "ltp1": [57, 34, 21, 20, 15, 13, 12, 13, 10, 10, 9, 10, 9, 8, 7, 8],
    "ltp2": [15, 16, 14, 12, 12, 12, 11, 11, 11, 10, 9, 9, 9, 9, 8, 8, 8, 8, 7, 7, 6, 6, 5, 4, 5, 4, 4, 4, 3, 4, 3, 2],
    "ltp_scale": [128, 64, 64],
    "rate_unvoiced": [15, 51, 12, 46, 45, 13, 33, 27, 14],
    "rate_voiced": [33, 30, 36, 17, 34, 49, 18, 21, 18],
    "lsb": [136, 120],
}
NLSF2_NB = [
    [1, 1, 1, 15, 224, 11, 1, 1, 1], [1, 1, 2, 34, 183, 32, 1, 1, 1], [1, 1, 4, 42, 149, 55, 2, 1, 1],
    [1, 1, 8, 52, 123, 61, 8, 1, 1], [1, 3, 16, 53, 101, 74, 6, 1, 1], [1, 3, 17, 55, 90, 73, 15, 1, 1],
    [1, 7, 24, 53, 74, 67, 26, 3, 1], [1, 1, 18, 63, 78, 58, 30, 6, 1],
]
NLSF2_WB = [
    [1, 1, 1, 9, 232, 9, 1, 1, 1], [1, 1, 2, 28, 186, 35, 1, 1, 1], [1, 1, 3, 42, 152, 53, 2, 1, 1],
    [1, 1, 10, 49, 126, 65, 2, 1, 1], [1, 4, 19, 48, 100, 77, 5, 1, 1], [1, 1, 14, 54, 100, 72, 12, 1, 1],
    [1, 1, 15, 61, 87, 61, 25, 4, 1], [1, 7, 21, 50, 77, 81, 17, 1, 1],
]
PULSES = [
    [131, 74, 25, 8, 3, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
    [58, 93, 60, 23, 7, 3, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
    [43, 51, 46, 33, 24, 16, 11, 8, 6, 3, 3, 3, 2, 1, 1, 2, 1, 2],
    [17, 52, 71, 57, 31, 12, 5, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1],
    [6, 21, 41, 53, 49, 35, 21, 11, 6, 3, 2, 2, 1, 1, 1, 1, 1, 1],
    [7, 14, 22, 28, 29, 28, 25, 20, 17, 13, 11, 9, 7, 5, 4, 4, 3, 10],
    [2, 5, 14, 29, 42, 46, 41, 31, 19, 11, 6, 3, 2, 1, 1, 1, 1, 1],
    [1, 2, 4, 10, 19, 29, 35, 37, 34, 28, 20, 14, 8, 5, 4, 2, 2, 2],
    [1, 2, 2, 5, 9, 14, 20, 24, 27, 28, 26, 23, 20, 15, 11, 8, 6, 15],
    [1, 1, 1, 6, 27, 58, 56, 39, 25, 14, 10, 6, 3, 3, 2, 1, 1, 2],
]
SHELL = [
    [[126, 130], [56, 142, 58], [25, 101, 104, 26], [12, 60, 108, 64, 12], [7, 35, 84, 87, 37, 6], [4, 20, 59, 86, 63, 21, 3],
     [3, 12, 38, 72, 75, 42, 12, 2], [2, 8, 25, 54, 73, 59, 27, 7, 1], [2, 5, 17, 39, 63, 65, 42, 18, 4, 1],
     [1, 4, 12, 28, 49, 63, 54, 30, 11, 3, 1], [1, 4, 8, 20, 37, 55, 57, 41, 22, 8, 2, 1], [1, 3, 7, 15, 28, 44, 53, 48, 33, 16, 6, 1, 1],
     [1, 2, 6, 12, 21, 35, 47, 48, 40, 25, 12, 5, 1, 1], [1, 1, 4, 10, 17, 27, 37, 47, 43, 33, 21, 9, 4, 1, 1],
     [1, 1, 1, 8, 14, 22, 33, 40, 43, 38, 28, 16, 8, 1, 1, 1], [1, 1, 1, 1, 13, 18, 27, 36, 41, 41, 34, 24, 14, 1, 1, 1, 1]],
    [[127, 129], [53, 149, 54], [22, 105, 106, 23], [11, 61, 111, 63, 10], [6, 35, 86, 88, 36, 5], [4, 20, 59, 87, 62, 21, 3],
     [3, 13, 40, 71, 73, 41, 13, 2], [3, 9, 27, 53, 70, 56, 28, 9, 1], [3, 8, 19, 37, 57, 61, 44, 20, 6, 1],
     [3, 7, 15, 28, 44, 54, 49, 33, 17, 5, 1], [1, 7, 13, 22, 34, 46, 48, 38, 28, 14, 4, 1], [1, 1, 11, 22, 27, 35, 42, 47, 33, 25, 10, 1, 1],
     [1, 1, 6, 14, 26, 37, 43, 43, 37, 26, 14, 6, 1, 1], [1, 1, 4, 10, 20, 31, 40, 42, 40, 31, 20, 10, 4, 1, 1],
     [1, 1, 3, 8, 16, 26, 35, 38, 38, 35, 26, 16, 8, 3, 1, 1], [1, 1, 2, 6, 12, 21, 30, 36, 38, 36, 30, 21, 12, 6, 2, 1, 1]],
    [[127, 129], [49, 157, 50], [20, 107, 109, 20], [11, 60, 113, 62, 10], [7, 36, 84, 87, 36, 6], [6, 24, 57, 82, 60, 23, 4],
     [5, 18, 39, 64, 68, 42, 16, 4], [6, 14, 29, 47, 61, 52, 30, 14, 3], [1, 15, 23, 35, 51, 50, 40, 30, 10, 1],
     [1, 1, 21, 32, 42, 52, 46, 41, 18, 1, 1], [1, 6, 16, 27, 36, 42, 42, 36, 27, 16, 6, 1], [1, 5, 12, 21, 31, 38, 40, 38, 31, 21, 12, 5, 1],
     [1, 3, 9, 17, 26, 34, 38, 38, 34, 26, 17, 9, 3, 1], [1, 3, 7, 14, 22, 29, 34, 36, 34, 29, 22, 14, 7, 3, 1],
     [1, 2, 5, 11, 18, 25, 31, 35, 35, 31, 25, 18, 11, 5, 2, 1], [1, 1, 4, 9, 15, 21, 28, 32, 34, 32, 28, 21, 15, 9, 4, 1, 1]],
    [[128, 128], [42, 172, 42], [21, 107, 107, 21], [12, 60, 112, 61, 11], [8, 34, 86, 86, 35, 7], [8, 23, 55, 90, 55, 20, 5],
     [5, 15, 38, 72, 72, 36, 15, 3], [6, 12, 27, 52, 77, 47, 20, 10, 5], [6, 19, 28, 35, 40, 40, 35, 28, 19, 6],
     [4, 14, 22, 31, 37, 40, 37, 31, 22, 14, 4], [3, 10, 18, 26, 33, 38, 38, 33, 26, 18, 10, 3], [2, 8, 13, 21, 29, 36, 38, 36, 29, 21, 13, 8, 2],
     [1, 5, 10, 17, 25, 32, 38, 38, 32, 25, 17, 10, 5, 1], [1, 4, 7, 13, 21, 29, 35, 36, 35, 29, 21, 13, 7, 4, 1],
     [1, 2, 5, 10, 17, 25, 32, 36, 36, 32, 25, 17, 10, 5, 2, 1], [1, 2, 4, 7, 13, 21, 28, 34, 36, 34, 28, 21, 13, 7, 4, 2, 1]],
]
# Table 52: the first symbol's share of each sign PDF, by signal type,
# offset type, then pulses 0 to 6+.
SIGN = [2, 207, 189, 179, 174, 163, 157, 58, 245, 238, 232, 225, 220, 211,
        1, 210, 190, 178, 169, 162, 152, 48, 242, 235, 224, 214, 205, 190,
        1, 162, 152, 147, 144, 141, 138, 8, 203, 187, 176, 168, 161, 154]
STEREO_W = [-13732, -10050, -8266, -7526, -6500, -5000, -2950, -820, 820, 2950, 5000, 6500, 7526, 8266, 10050, 13732]
SEL_NB = ["aaaaaaaaaa", "bdbccbcbbb", "cbbbbbbbbb", "bccccbcbbb", "cddddccccc", "afddccccbb", "accccccccb", "cdgeeefeff",
          "ceffefegee", "ceehefeffe", "edddcdcccc", "bffgefefff", "chegffffff", "chfffffgfe", "ddfeefefee", "cddffeeeee",
          "ceegefefff", "cfegfffefe", "chefefefff", "cfeghgfgfe", "dghegffgef", "chgeeefeff", "effeggfgfe", "cffgfgegee",
          "efffdheffe", "cdeffgeffe", "cdcddecddd", "bbcccccdcc", "effgggfgef", "dffeeeeddc", "cfdhffeefe", "eefefgfgfe"]
SEL_WB = ["iiiiiiiiiiiiiiii", "klllllkkkkkjjjil", "knnlpmmnknmnnmll", "ikjkkjjjjjiiiiij", "ionmompnmmmnnmml", "ilnnmllnllllllkm",
          "iiiiiiiiiiiiiiii", "ikolpknlmnnmllkl", "iokoomnmonmmnlll", "kjiiiiiiiiiiiiii", "ijiiiiiiiiiiiiij", "kklmnlllllllkkjl",
          "kkllmllllllllkjl", "lmmmommnlnmmnmlm", "iomnmpnkonpmmlnl", "ijijjjjjjjiiiiji", "jonpnmnlmnmmmllm", "jllmmllnkllnnnlm",
          "kllkkklkjkjkjjjm", "iklnllkkkjjiiiii", "lmlnllkkjjjjjkkm", "kolppmnmnlnllkll", "klnoolnlmmllllkm", "jllmmmmlnnnljjjj",
          "knloompmmnlmmlll", "iojjiiiiiiiiiiii", "ioolnknnlmmppmmm", "llplnmlllkklllkl", "iijiiikjkjjkkkjj", "ilknllklkjiijiij",
          "lnnmpnllklkkjiji", "klnlmlllkjkomiii"]
PRED_NB = ["ABAAAAAAA", "BAAAAAAAA", "AAAAAAAAA", "BBBAAAABA", "ABAAAAAAA", "ABAAAAAAA", "BABBAAABA", "ABBAABBAA",
           "AABBABABB", "AABBAABBB", "AAAAAAAAA", "ABABBBBBA", "ABABBBBBA", "ABBBBBBBA", "BABBABBBB", "ABBBBBABA",
           "AABBABABA", "AABBBABBB", "ABBAABBBA", "AAABBBABA", "ABBAABABA", "ABBAAABBA", "AAAAABBBB", "AABBAAABB",
           "AAABABBBB", "ABBBBBBBA", "AAAAAAAAA", "AAAAAAAAA", "AABABBABA", "BAABAAAAA", "AAABBABAB", "BABBABBBB"]
PRED_WB = ["CCCCCCCCCCCCCCD", "CCCCCCCCCCCCCCC", "CCDCCDDDCDDDDCC", "CCCCCCCCCCCCDCC", "CDDCDCDDCDDDDDC", "CCDCCCCCCCCCCCC",
           "DCCCCCCCCCCDCDC", "CDDCCCDCDDDCDCD", "CDCDDCDCDCDDDDD", "CCCCCCCCCCCCCCD", "CDCCCCCCCCCCCCC", "CCDCDDDDDDDCDCC",
           "CCDCCDCDCDCCDCC", "CCCCDDCDCDDDDCC", "CDCCCDDCDDDCDDD", "CCDDCCCCCCCCDDC", "CDDCDCDDDDDCDCC", "CCDCCCCDCCDDDCC",
           "CCCCCCCCCCCCCCD", "CCCCCCCCCCCCDCC", "CCCCCCCCCCCCCCC", "CDCDCDDCDCDCDDC", "CCDDDDCDDCCDDCC", "CDDCDCDCDCCCCDC",
           "CCCDDCDCDDDDDDD", "CCCCCCCCCCCCCCD", "CDDCCCDDCCDDDDD", "CCCCCDCDDDDCDDD", "CCCCCCCCCCCCCCD", "CCCCCCCCCCCCCCD",
           "DCCCCCCCCCCDCCC", "CCDCCDDDCCDCCDC"]
PRED_A = [179, 138, 140, 148, 151, 149, 153, 151, 163]
PRED_B = [116, 67, 82, 59, 92, 72, 100, 89, 92]
PRED_C = [175, 148, 160, 176, 178, 173, 174, 164, 177, 174, 196, 182, 198, 192, 182]
PRED_D = [68, 62, 66, 60, 72, 117, 85, 90, 118, 136, 151, 142, 160, 142, 155]
CB1_NB = [
    [12, 35, 60, 83, 108, 132, 157, 180, 206, 228], [15, 32, 55, 77, 101, 125, 151, 175, 201, 225],
    [19, 42, 66, 89, 114, 137, 162, 184, 209, 230], [12, 25, 50, 72, 97, 120, 147, 172, 200, 223],
    [26, 44, 69, 90, 114, 135, 159, 180, 205, 225], [13, 22, 53, 80, 106, 130, 156, 180, 205, 228],
    [15, 25, 44, 64, 90, 115, 142, 168, 196, 222], [19, 24, 62, 82, 100, 120, 145, 168, 190, 214],
    [22, 31, 50, 79, 103, 120, 151, 170, 203, 227], [21, 29, 45, 65, 106, 124, 150, 171, 196, 224],
    [30, 49, 75, 97, 121, 142, 165, 186, 209, 229], [19, 25, 52, 70, 93, 116, 143, 166, 192, 219],
    [26, 34, 62, 75, 97, 118, 145, 167, 194, 217], [25, 33, 56, 70, 91, 113, 143, 165, 196, 223],
    [21, 34, 51, 72, 97, 117, 145, 171, 196, 222], [20, 29, 50, 67, 90, 117, 144, 168, 197, 221],
    [22, 31, 48, 66, 95, 117, 146, 168, 196, 222], [24, 33, 51, 77, 116, 134, 158, 180, 200, 224],
    [21, 28, 70, 87, 106, 124, 149, 170, 194, 217], [26, 33, 53, 64, 83, 117, 152, 173, 204, 225],
    [27, 34, 65, 95, 108, 129, 155, 174, 210, 225], [20, 26, 72, 99, 113, 131, 154, 176, 200, 219],
    [34, 43, 61, 78, 93, 114, 155, 177, 205, 229], [23, 29, 54, 97, 124, 138, 163, 179, 209, 229],
    [30, 38, 56, 89, 118, 129, 158, 178, 200, 231], [21, 29, 49, 63, 85, 111, 142, 163, 193, 222],
    [27, 48, 77, 103, 133, 158, 179, 196, 215, 232], [29, 47, 74, 99, 124, 151, 176, 198, 220, 237],
    [33, 42, 61, 76, 93, 121, 155, 174, 207, 225], [29, 53, 87, 112, 136, 154, 170, 188, 208, 227],
    [24, 30, 52, 84, 131, 150, 166, 186, 203, 229], [37, 48, 64, 84, 104, 118, 156, 177, 201, 230],
]
CB1_WB = [
    [7, 23, 38, 54, 69, 85, 100, 116, 131, 147, 162, 178, 193, 208, 223, 239],
    [13, 25, 41, 55, 69, 83, 98, 112, 127, 142, 157, 171, 187, 203, 220, 236],
    [15, 21, 34, 51, 61, 78, 92, 106, 126, 136, 152, 167, 185, 205, 225, 240],
    [10, 21, 36, 50, 63, 79, 95, 110, 126, 141, 157, 173, 189, 205, 221, 237],
    [17, 20, 37, 51, 59, 78, 89, 107, 123, 134, 150, 164, 184, 205, 224, 240],
    [10, 15, 32, 51, 67, 81, 96, 112, 129, 142, 158, 173, 189, 204, 220, 236],
    [8, 21, 37, 51, 65, 79, 98, 113, 126, 138, 155, 168, 179, 192, 209, 218],
    [12, 15, 34, 55, 63, 78, 87, 108, 118, 131, 148, 167, 185, 203, 219, 236],
    [16, 19, 32, 36, 56, 79, 91, 108, 118, 136, 154, 171, 186, 204, 220, 237],
    [11, 28, 43, 58, 74, 89, 105, 120, 135, 150, 165, 180, 196, 211, 226, 241],
    [6, 16, 33, 46, 60, 75, 92, 107, 123, 137, 156, 169, 185, 199, 214, 225],
    [11, 19, 30, 44, 57, 74, 89, 105, 121, 135, 152, 169, 186, 202, 218, 234],
    [12, 19, 29, 46, 57, 71, 88, 100, 120, 132, 148, 165, 182, 199, 216, 233],
    [17, 23, 35, 46, 56, 77, 92, 106, 123, 134, 152, 167, 185, 204, 222, 237],
    [14, 17, 45, 53, 63, 75, 89, 107, 115, 132, 151, 171, 188, 206, 221, 240],
    [9, 16, 29, 40, 56, 71, 88, 103, 119, 137, 154, 171, 189, 205, 222, 237],
    [16, 19, 36, 48, 57, 76, 87, 105, 118, 132, 150, 167, 185, 202, 218, 236],
    [12, 17, 29, 54, 71, 81, 94, 104, 126, 136, 149, 164, 182, 201, 221, 237],
    [15, 28, 47, 62, 79, 97, 115, 129, 142, 155, 168, 180, 194, 208, 223, 238],
    [8, 14, 30, 45, 62, 78, 94, 111, 127, 143, 159, 175, 192, 207, 223, 239],
    [17, 30, 49, 62, 79, 92, 107, 119, 132, 145, 160, 174, 190, 204, 220, 235],
    [14, 19, 36, 45, 61, 76, 91, 108, 121, 138, 154, 172, 189, 205, 222, 238],
    [12, 18, 31, 45, 60, 76, 91, 107, 123, 138, 154, 171, 187, 204, 221, 236],
    [13, 17, 31, 43, 53, 70, 83, 103, 114, 131, 149, 167, 185, 203, 220, 237],
    [17, 22, 35, 42, 58, 78, 93, 110, 125, 139, 155, 170, 188, 206, 224, 240],
    [8, 15, 34, 50, 67, 83, 99, 115, 131, 146, 162, 178, 193, 209, 224, 239],
    [13, 16, 41, 66, 73, 86, 95, 111, 128, 137, 150, 163, 183, 206, 225, 241],
    [17, 25, 37, 52, 63, 75, 92, 102, 119, 132, 144, 160, 175, 191, 212, 231],
    [19, 31, 49, 65, 83, 100, 117, 133, 147, 161, 174, 187, 200, 213, 227, 242],
    [18, 31, 52, 68, 88, 103, 117, 126, 138, 149, 163, 177, 192, 207, 223, 239],
    [16, 29, 47, 61, 76, 90, 106, 119, 133, 147, 161, 176, 193, 209, 224, 240],
    [15, 21, 35, 50, 61, 73, 86, 97, 110, 119, 129, 141, 175, 198, 218, 237],
]
DELTA_MIN_NB = [250, 3, 6, 3, 3, 3, 4, 3, 3, 3, 461]
DELTA_MIN_WB = [100, 3, 40, 3, 3, 3, 5, 14, 14, 10, 11, 3, 8, 9, 7, 3, 347]
ORDER_NB = [0, 9, 6, 3, 4, 5, 8, 1, 2, 7]
ORDER_WB = [0, 15, 8, 7, 4, 11, 12, 3, 2, 13, 10, 5, 6, 9, 14, 1]
COS = [4096, 4095, 4091, 4085, 4076, 4065, 4052, 4036, 4017, 3997, 3973, 3948, 3920, 3889, 3857, 3822, 3784, 3745, 3703, 3659,
       3613, 3564, 3513, 3461, 3406, 3349, 3290, 3229, 3166, 3102, 3035, 2967, 2896, 2824, 2751, 2676, 2599, 2520, 2440, 2359,
       2276, 2191, 2106, 2019, 1931, 1842, 1751, 1660, 1568, 1474, 1380, 1285, 1189, 1093, 995, 897, 799, 700, 601, 501, 401,
       301, 201, 101, 0]
COS = COS + [-v for v in reversed(COS[:-1])]
CONTOUR_NB10 = [[0, 0], [1, 0], [0, 1]]
CONTOUR_NB20 = [[0, 0, 0, 0], [2, 1, 0, -1], [-1, 0, 1, 2], [-1, 0, 0, 1], [-1, 0, 0, 0], [0, 0, 0, 1], [0, 0, 1, 1],
                [1, 1, 0, 0], [1, 0, 0, 0], [0, 0, 0, -1], [1, 0, 0, -1]]
CONTOUR_10 = [[0, 0], [0, 1], [1, 0], [-1, 1], [1, -1], [-1, 2], [2, -1], [-2, 2], [2, -2], [-2, 3], [3, -2], [-3, 3]]
CONTOUR_20 = [[0, 0, 0, 0], [0, 0, 1, 1], [1, 1, 0, 0], [-1, 0, 0, 0], [0, 0, 0, 1], [1, 0, 0, 0], [-1, 0, 0, 1],
              [0, 0, 0, -1], [-1, 0, 1, 2], [1, 0, 0, -1], [-2, -1, 1, 2], [2, 1, 0, -1], [-2, 0, 0, 2], [-2, 0, 1, 3],
              [2, 1, -1, -2], [-3, -1, 1, 3], [2, 0, 0, -2], [3, 1, 0, -2], [-3, -1, 2, 4], [-4, -1, 1, 4], [3, 1, -1, -3],
              [-4, -1, 2, 5], [4, 2, -1, -3], [4, 1, -1, -4], [-5, -1, 2, 6], [5, 2, -1, -4], [-6, -2, 2, 6], [-5, -2, 2, 5],
              [6, 2, -1, -5], [-7, -2, 3, 8], [6, 2, -2, -6], [5, 2, -2, -5], [8, 3, -2, -7], [-9, -3, 3, 9]]
LTP_CB = [
    [[4, 6, 24, 7, 5], [0, 0, 2, 0, 0], [12, 28, 41, 13, -4], [-9, 15, 42, 25, 14], [1, -2, 62, 41, -9], [-10, 37, 65, -4, 3],
     [-6, 4, 66, 7, -8], [16, 14, 38, -3, 33]],
    [[13, 22, 39, 23, 12], [-1, 36, 64, 27, -6], [-7, 10, 55, 43, 17], [1, 1, 8, 1, 1], [6, -11, 74, 53, -9], [-12, 55, 76, -12, 8],
     [-3, 3, 93, 27, -4], [26, 39, 59, 3, -8], [2, 0, 77, 11, 9], [-8, 22, 44, -6, 7], [40, 9, 26, 3, 9], [-7, 20, 101, -7, 4],
     [3, -8, 42, 26, 0], [-15, 33, 68, 2, 23], [-2, 55, 46, -2, 15], [3, -1, 21, 16, 41]],
    [[-6, 27, 61, 39, 5], [-11, 42, 88, 4, 1], [-2, 60, 65, 6, -4], [-1, -5, 73, 56, 1], [-9, 19, 94, 29, -9], [0, 12, 99, 6, 4],
     [8, -19, 102, 46, -13], [3, 2, 13, 3, 2], [9, -21, 84, 72, -18], [-11, 46, 104, -22, 8], [18, 38, 48, 23, 0],
     [-16, 70, 83, -21, 11], [5, -11, 117, 22, -8], [-6, 23, 117, -12, 3], [3, -8, 95, 28, 4], [-10, 15, 77, 60, -15],
     [-1, 4, 124, 2, -4], [3, 38, 84, 24, -25], [2, 13, 42, 13, 31], [21, -4, 56, 46, -1], [-1, 35, 79, -13, 19],
     [-7, 65, 88, -9, -14], [20, 4, 81, 49, -29], [20, 0, 75, 3, -17], [5, -9, 44, 92, -8], [1, -3, 22, 69, 31],
     [-6, 95, 41, -12, 5], [39, 67, 16, -4, 1], [0, -6, 120, 55, -36], [-13, 44, 122, 4, -24], [81, 5, 11, 3, 7], [2, 0, 9, 10, 88]],
]
# libopus' resampler (non-normative: RFC 6716 4.2.9 leaves it to the
# decoder); the up-by-two all-pass sections and the 12-phase FIR, found in
# the build by the first row and the sections' coefficients.
UP2_0 = [1746, 14986, 39083 - 65536]
UP2_1 = [6854, 25769, 55542 - 65536]


def icdf(pdf):
    out, c = [], 0
    for p in pdf:
        c += p
        out.append(256 - c)
    assert out[-1] == 0
    return out


def main():
    b = Path(sys.argv[1]).read_bytes()
    out = []

    def found(name, data):
        i = b.find(data)
        assert i >= 0, f"{name}: the RFC's table is not libopus'"
        return i

    def table(name, ty, vals, per=24):
        rows = [", ".join(str(v) for v in vals[k:k + per]) for k in range(0, len(vals), per)]
        out.append(f"pub const {name}: [{ty}; {len(vals)}] = [\n    " + ",\n    ".join(rows) + ",\n];\n")

    def u8(name, vals, rust=None):
        found(name, bytes(vals))
        table(rust or name.upper(), "u8", vals)

    # inverse CDFs, each found whole in libopus
    for k in ["stereo1", "uniform3", "uniform5", "mid_only", "uniform8", "delta_gain", "nlsf_ext", "interp", "lag_high",
              "uniform4", "uniform6", "lag_delta", "contour_nb10", "contour_nb20", "contour_10", "contour_20",
              "periodicity", "ltp0", "ltp1", "ltp2", "ltp_scale", "lsb"]:
        u8(k, icdf(PDF[k]), "ICDF_" + k.upper())
    # the first symbol is impossible in these: libopus' tables start at the second
    u8("lbrr2", icdf(PDF["lbrr2"][1:]), "ICDF_LBRR2")
    u8("lbrr3", icdf(PDF["lbrr3"][1:]), "ICDF_LBRR3")
    u8("type_inactive", icdf(PDF["type_inactive"][:2]), "ICDF_TYPE_INACTIVE")
    u8("type_active", icdf(PDF["type_active"][2:]), "ICDF_TYPE_ACTIVE")
    u8("gain", sum((icdf(PDF[k]) for k in ["gain_inactive", "gain_unvoiced", "gain_voiced"]), []), "ICDF_GAIN")
    u8("rate", icdf(PDF["rate_unvoiced"]) + icdf(PDF["rate_voiced"]), "ICDF_RATE")
    u8("pulses", sum((icdf(r) for r in PULSES), []), "ICDF_PULSES")
    for k, rows in enumerate(SHELL):
        u8(f"shell{k}", sum((icdf(r) for r in rows), []), f"ICDF_SHELL{k}")
    u8("sign", [256 - p for p in SIGN], "ICDF_SIGN")
    u8("nlsf1_nb", icdf(PDF["nlsf1_nb_unvoiced"]) + icdf(PDF["nlsf1_nb_voiced"]), "ICDF_NLSF1_NB")
    u8("nlsf1_wb", icdf(PDF["nlsf1_wb_unvoiced"]) + icdf(PDF["nlsf1_wb_voiced"]), "ICDF_NLSF1_WB")
    u8("nlsf2_nb", sum((icdf(r) for r in NLSF2_NB), []), "ICDF_NLSF2_NB")
    u8("nlsf2_wb", sum((icdf(r) for r in NLSF2_WB), []), "ICDF_NLSF2_WB")

    # the stage-2 codebook and prediction weight chosen per coefficient,
    # packed two coefficients a byte as libopus packs them
    def packed(name, sels, preds, base, pbase):
        order = len(sels[0])
        bytes_ = []
        for row, prow in zip(sels, preds):
            assert len(row) == order and len(prow) == order - 1
            ent = [((ord(row[i]) - base) << 1) | (ord(prow[i]) - pbase if i < order - 1 else 0) for i in range(order)]
            bytes_ += [ent[i] | ent[i + 1] << 4 for i in range(0, order, 2)]
        # libopus sets the last coefficient's prediction bit, which nothing
        # reads (there are order - 1 weights): matched either way
        pat = b""
        for k, v in enumerate(bytes_):
            last = k % (order // 2) == order // 2 - 1
            pat += b"[" + re.escape(bytes([v])) + re.escape(bytes([v | 0x10])) + b"]" if last else re.escape(bytes([v]))
        assert re.search(pat, b, re.S), f"{name}: the RFC's table is not libopus'"
        table(name.upper(), "u8", bytes_)

    packed("nlsf_sel_nb", SEL_NB, PRED_NB, ord("a"), ord("A"))
    packed("nlsf_sel_wb", SEL_WB, PRED_WB, ord("i"), ord("C"))
    u8("nlsf_pred_nb", PRED_A + PRED_B, "NLSF_PRED_NB")
    u8("nlsf_pred_wb", PRED_C + PRED_D, "NLSF_PRED_WB")
    # the stage-1 weights (RFC 4.2.7.5.3), computed as the decoder does;
    # libopus keeps them as a table: found, they prove the decoder's sum
    def ilog(v):
        return v.bit_length()

    for cb in (CB1_NB, CB1_WB):
        w = []
        for row in cb:
            d = len(row)
            for k in range(d):
                prev = row[k - 1] if k else 0
                nxt = row[k + 1] if k + 1 < d else 256
                w2 = (1024 // (row[k] - prev) + 1024 // (nxt - row[k])) << 16
                i = ilog(w2)
                f = (w2 >> (i - 8)) & 127
                y = (32768 if i & 1 else 46214) >> ((32 - i) >> 1)
                w.append(y + ((213 * f * y) >> 16))
        found(f"cb1 weights {len(cb[0])}", struct.pack(f"<{len(w)}h", *w))
    u8("nlsf_cb1_nb", sum(CB1_NB, []), "NLSF_CB1_NB")
    u8("nlsf_cb1_wb", sum(CB1_WB, []), "NLSF_CB1_WB")
    for name, v in [("NLSF_DELTA_MIN_NB", DELTA_MIN_NB), ("NLSF_DELTA_MIN_WB", DELTA_MIN_WB)]:
        found(name, struct.pack(f"<{len(v)}h", *v))
        table(name, "i16", v)
    for name, v in [("NLSF_ORDER_NB", ORDER_NB), ("NLSF_ORDER_WB", ORDER_WB)]:
        found(name, bytes(v))
        table(name, "u8", v)
    # libopus keeps 2cos (Q12); the RFC prints cos
    found("cos", struct.pack("<129h", *[2 * v for v in COS]))
    table("LSF_COS", "i16", COS, 16)
    found("stereo weights", struct.pack("<16h", *STEREO_W))
    table("STEREO_W", "i16", STEREO_W, 16)

    # pitch contours, stored a subframe to a row in libopus
    for name, cb in [("CONTOUR_NB10", CONTOUR_NB10), ("CONTOUR_NB20", CONTOUR_NB20), ("CONTOUR_10", CONTOUR_10),
                     ("CONTOUR_20", CONTOUR_20)]:
        t = [cb[i][s] for s in range(len(cb[0])) for i in range(len(cb))]
        found(name, struct.pack(f"<{len(t)}b", *t))
        table(name, "i8", t)
    for k, cb in enumerate(LTP_CB):
        t = sum(cb, [])
        found(f"ltp{k}", struct.pack(f"<{len(t)}b", *t))
        table(f"LTP_CB{k}", "i8", t, 20)

    # the resampler's sections and its FIR (12 phases of 4 taps, the other
    # half its mirror), read from the build after its first row
    # the compiler folds the all-pass sections' six coefficients into
    # libopus' code as immediates: all six within one function's 400 bytes
    six = UP2_0 + UP2_1
    at = {v: [m.start() for m in re.finditer(re.escape(struct.pack("<i", v)), b)] for v in six}
    assert any(all(any(abs(q - p) < 400 for q in at[v]) for v in six) for p in at[six[0]]), "up2 sections"
    for name, v in [("UP2_0", UP2_0), ("UP2_1", UP2_1)]:
        table(name, "i16", v)
    i = found("frac FIR", struct.pack("<4h", 189, -600, 617, 30567))
    fir = list(struct.unpack("<48h", b[i:i + 96]))
    # each phase's taps sum to about 32768 with its mirror's
    for p in range(12):
        s = sum(fir[4 * p:4 * p + 4]) + sum(fir[4 * (11 - p):4 * (11 - p) + 4])
        assert abs(s - 32768) < 64, (p, s)
    table("FRAC_FIR", "i16", fir, 4)

    path = ROOT / "kernel" / "opus" / "src" / "silk_tables.rs"
    head = ("//! SILK's fixed tables (RFC 6716 Tables 4 to 53 as the decoder reads them),\n"
            "//! written by `tools/music/gen_silk.py` from the RFC's text, each found byte\n"
            "//! for byte in libopus' build before it is written; the resampler's (non-\n"
            "//! normative) sections and FIR read from libopus.\n\n")
    path.write_text(head + "\n".join(out), encoding="utf-8", newline="\n")
    print(f"{path.relative_to(ROOT)}: {len(out)} tables")


if __name__ == "__main__":
    main()
