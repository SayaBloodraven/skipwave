---
title: SKIPWAVE-KEYGEN
section: 1
header: User Commands
date: 2026-11-10
---

# NAME

skipwave-keygen - make the table files for a named HF and FM keying

# SYNOPSIS

**skipwave-keygen** **--name** *NAME* **--out** *DIR*

# DESCRIPTION

**skipwave-keygen** writes the table files for a named waveform keying, for HF
and for FM. Stations only hear each other if they load the same keying, so a
group can share a channel and react only to its own members. Load the result
in **skipwave**(1) with **--hf-keying-dir** *DIR*/hf_keying or
**--fm-keying-dir** *DIR*/fm_keying, and in **skipwave-monitor**(1) with
**--hf-keying-dir** *DIR*/hf_keying.

The name is the whole definition: the same name gives the same files on every
machine. A named keying is not encryption and gives no privacy. It cannot
talk to VARA or to stations on any other keying. On amateur bands, publish
the name you use.

# OPTIONS

**--name** *NAME*

:   Name of the keying: 1-64 characters of A-Z, a-z, 0-9, '-', '_' and '.'.
    Case sensitive.

**--out** *DIR*

:   Directory to write, created if needed. The keyings go in its
    subdirectories hf_keying and fm_keying, which must not already hold files.

**-h**, **--help**, **-V**, **--version**

:   Print the usage or the version and exit.

# FILES

*DIR*/hf_keying/Binary1.dat, Binary2.dat, Binary3.dat, Mod1.dat, Mod2.dat

:   The HF tables.

*DIR*/fm_keying/Binary1.dat, Binary2.dat

:   The FM tables, narrow and wide.

*DIR*/hf_keying/xara-keying.txt, *DIR*/fm_keying/xara-keying.txt

:   Name, kind, generator version and control-code seed offsets.

# EXIT STATUS

**0**

:   Success.

**1**

:   The files could not be written.

**2**

:   Usage error.

# SEE ALSO

**skipwave**(1), **skipwave-monitor**(1)
