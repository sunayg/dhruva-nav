<!-- SPDX-License-Identifier: GPL-3.0-or-later -->
# Made-up CM93 dictionary for tests

These two files are invented. They use the real line format
(`NAME|number|...` for classes, `NAME|number|aTYPE|...` for attributes) but
not the real numbers. Do not replace them with real `.DIC` files.

Classes (CM93OBJ.DIC): 1 M_COVR, 2 _m_sor, 3 DEPARE, 4 ITDARE, 5 LIGHTS,
6 BOYLAT, 7 _slgto, 8 $AREAS, 9 LNDARE, 10 SOUNDG, 11 SPOGRD, 12 FSHHAV,
13 OFSPRD, 14 LITFLT, 15 BCNSPP, 16 TOWERS, 17 _boygn, 18 _bcngn, 19 _extgn,
20 BOYSPP.

Attributes (CM93ATTR.DIC): 1 OBJNAM, 2 INFORM (aSTRING); 3 COLMAR, 4 QUASOU,
5 CATLIT (aLIST); 6 RECDAT, 7 $SCODE (aSTRING); 8 _wgsox, 9 _wgsoy (aFLOAT);
10 DRVAL1 (aWORD10); 11 VALSOU (aFLOAT); 12 CATCOV (aBYTE); 13 BIGNUM
(aLONG); 14 CMPLX1 (aCMPLX); 15 UNUSED (aNotUsed, so it has no type);
16 COLMAR, 17 QUASOU, 18 CATLIT (aBYTE: the integer forms the mapping
changes; 3-5 are the list forms); 19 _dgdat (aSTRING). The last line is
junk and must be skipped.
