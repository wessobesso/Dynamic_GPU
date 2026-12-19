/*
 * DynamicGPU - VM-specific NVIDIA Platform Controllers and Framework device
 *
 * Derived from the user's Lenovo ssdt21.dsl. Laptop-only EC, SystemMemory,
 * SystemIO, and root-port Notify operations are intentionally omitted.
 *
 * This is source ASL. Compile on the Arch host with:
 *   iasl -tc SSDT_NPCF.dsl
 *
 * Do not attach until compilation and AML inspection succeed.
 */

DefinitionBlock ("", "SSDT", 2, "DYNGPU", "NPCFVM", 0x00000001)
{
    Scope (\_SB)
    {
        Device (NPCF)
        {
            Name (ACBT, 0x50)
            Name (DCBT, Zero)
            Name (DBAC, Zero)
            Name (DBDC, Zero)
            Name (AMAT, 0x78)
            Name (AMIT, 0xFF88)
            Name (ATPP, 0x0168)
            Name (DTPP, Zero)
            Name (TPPL, 0x000222E0)
            Name (DROS, Zero)
            Name (LTBL, Zero)
            Name (STBL, Zero)
            Name (HPCT, 0x02)
            Name (IOBS, Zero)
            Name (CMPL, 0x33)
            Name (CNPL, 0x10)
            Name (CUSL, Zero)
            Name (CUCT, Zero)

            Method (_HID, 0, NotSerialized)
            {
                Return ("NVDA0820")
            }

            Name (_UID, "NPCF")

            Method (_STA, 0, NotSerialized)
            {
                Return (0x0F)
            }

            Method (_DSM, 4, Serialized)
            {
                If ((Arg0 != ToUUID ("36b49710-2483-11e7-9598-0800200c9a66")))
                {
                    Return (Zero)
                }

                If ((ToInteger (Arg1) != 0x0200))
                {
                    Return (0x80000001)
                }

                Switch (ToInteger (Arg2))
                {
                    Case (Zero)
                    {
                        Return (Buffer (0x04)
                        {
                            0x07, 0x07, 0x00, 0x00
                        })
                    }

                    Case (One)
                    {
                        Return (Buffer (0x0E)
                        {
                            0x20, 0x03, 0x01, 0x00, 0x24, 0x04, 0x05,
                            0x01, 0x01, 0x01, 0x00, 0x00, 0x00, 0xAC
                        })
                    }

                    Case (0x02)
                    {
                        Name (PBD2, Buffer (0x31)
                        {
                            0x24, 0x05, 0x10, 0x1C, 0x01, 0x50, 0x00, 0x00,
                            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                            0x00, 0x68, 0x01, 0x00, 0x00, 0x78, 0x00, 0x00,
                            0x00, 0x88, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00,
                            0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                            0x00
                        })

                        CreateField (Arg3, 0x28, 0x02, NIGS)

                        If ((ToInteger (NIGS) == One))
                        {
                            CreateWordField (PBD2, 0x05, TGPA)
                            CreateWordField (PBD2, 0x07, TGPD)
                            CreateByteField (PBD2, 0x15, PC01)
                            CreateByteField (PBD2, 0x16, PC02)
                            CreateWordField (PBD2, 0x19, TPPA)
                            CreateWordField (PBD2, 0x1B, TPPD)
                            CreateWordField (PBD2, 0x1D, MAGA)
                            CreateWordField (PBD2, 0x1F, MAGD)
                            CreateWordField (PBD2, 0x21, MIGA)
                            CreateWordField (PBD2, 0x23, MIGD)

                            TGPA = Zero
                            TGPD = Zero
                            PC01 = Zero
                            PC02 = Zero
                            TPPA = Zero
                            TPPD = Zero
                            MAGA = Zero
                            MIGA = Zero
                            MAGD = Zero
                            MIGD = Zero
                        }

                        Return (PBD2)
                    }

                    Case (0x03)
                    {
                        Return (Buffer (0x3D)
                        {
                            0x11, 0x04, 0x13, 0x03, 0x00, 0xFF, 0x00, 0x28,
                            0x2D, 0x2D, 0x33, 0x33, 0x39, 0x39, 0x3F, 0x3F,
                            0x45, 0x42, 0x4B, 0x46, 0x50, 0xFF, 0xFF, 0x05,
                            0xFF, 0x00, 0x3C, 0x41, 0x41, 0x46, 0x46, 0x4B,
                            0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
                            0xFF, 0xFF, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
                            0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
                            0x00, 0x30, 0x34, 0x34, 0x3A
                        })
                    }

                    Case (0x04)
                    {
                        Return (Buffer (0x32)
                        {
                            0x11, 0x04, 0x2E, 0x01, 0x05, 0x00, 0x01, 0x02,
                            0x03, 0x04, 0x03, 0x01, 0x02, 0x03, 0x00, 0x02,
                            0x03, 0x04, 0x00, 0x02, 0x03, 0x04, 0x00, 0x02,
                            0x03, 0x04, 0x00, 0x02, 0x03, 0x04, 0x01, 0x02,
                            0x03, 0x04, 0x02, 0x02, 0x03, 0x04, 0x03, 0x03,
                            0x03, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04,
                            0x04, 0x04
                        })
                    }

                    Case (0x05)
                    {
                        Name (PBD5, Buffer (0x28) { 0x00 })
                        CreateByteField (PBD5, Zero, PTV5)
                        CreateByteField (PBD5, One, PHB5)
                        CreateByteField (PBD5, 0x02, TEB5)
                        CreateByteField (PBD5, 0x03, NTE5)
                        PTV5 = 0x11
                        PHB5 = 0x04
                        TEB5 = 0x24
                        NTE5 = One

                        CreateField (Arg3, 0x20, 0x03, INC5)
                        CreateDWordField (Arg3, 0x08, F5P1)
                        CreateDWordField (Arg3, 0x0C, F5P2)
                        CreateDWordField (PBD5, 0x04, F5O0)
                        CreateDWordField (PBD5, 0x08, F5O1)
                        CreateDWordField (PBD5, 0x0C, F5O2)
                        CreateDWordField (PBD5, 0x10, F5O3)
                        CreateDWordField (PBD5, 0x14, F5O4)
                        CreateDWordField (PBD5, 0x18, F5O5)
                        CreateDWordField (PBD5, 0x1C, F5O6)
                        CreateDWordField (PBD5, 0x20, F5O7)
                        CreateDWordField (PBD5, 0x24, F5O8)

                        Switch (ToInteger (INC5))
                        {
                            Case (Zero)
                            {
                                F5O0 = One
                            }
                            Case (One) { }
                            Case (0x02) { }
                            Case (0x03)
                            {
                                CUSL = (F5P1 & 0xFF)
                            }
                            Case (0x04)
                            {
                                CUCT = F5P2
                            }
                            Default
                            {
                                Return (0x80000002)
                            }
                        }

                        Return (PBD5)
                    }

                    Case (0x06)
                    {
                        Name (PBD6, Buffer (0x11) { 0x00 })
                        CreateByteField (PBD6, Zero, CCHV)
                        CreateByteField (PBD6, One, CCHB)
                        CreateByteField (PBD6, 0x02, CCTB)
                        CCHV = 0x10
                        CCHB = 0x05
                        CCTB = 0x0C

                        CreateField (Arg3, 0x28, 0x02, INC6)
                        If ((ToInteger (INC6) > One))
                        {
                            Return (0x80000002)
                        }

                        Return (PBD6)
                    }

                    Case (0x07)
                    {
                        Return (Zero)
                    }

                    Case (0x08)
                    {
                        Return (Buffer (0x16)
                        {
                            0x20, 0x04, 0x09, 0x02, 0x64, 0x40, 0x1F, 0x00,
                            0x00, 0x00, 0x00, 0x00, 0x00, 0x0A, 0x58, 0x1B,
                            0x00, 0x00, 0x00, 0x00, 0x00, 0x00
                        })
                    }

                    Case (0x09)
                    {
                        Return (Zero)
                    }

                    Case (0x0A)
                    {
                        Name (PBDA, Buffer (0x08) { 0x00 })
                        CreateByteField (PBDA, Zero, DTTV)
                        CreateByteField (PBDA, One, DTSH)
                        CreateByteField (PBDA, 0x02, DTSE)
                        CreateByteField (PBDA, 0x03, DTTE)
                        CreateDWordField (PBDA, 0x04, DTTL)
                        DTTV = 0x10
                        DTSH = 0x04
                        DTSE = 0x04
                        DTTE = One
                        DTTL = TPPL
                        Return (PBDA)
                    }
                }

                Return (0x80000002)
            }
        }
    }
}
