/*
 * DynamicGPU — NPCF SSDT with UART mailbox hooks (Phase C source).
 *
 * Derived from artifacts/nvpcf/SSDT_NPCF.dsl + Legion-style SNAP/UPDT.
 * Compiles offline. Do NOT inject into the live VM until Phase D review.
 *
 *   iasl -tc nvpcf-proxy/aml/SSDT_NPCF_MAILBOX.dsl
 *
 * UART ports 0x5E0-0x5E7 must be reserved for a QEMU isa-serial chardev
 * connected to nvpcf-proxy --fixture. No host physical addresses. Func 6
 * is rejected. Battery SSDT1 is intentionally not defined here.
 */

DefinitionBlock ("", "SSDT", 2, "DYNGPU", "NPCFMBX", 0x00000001)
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
            Name (CUSL, Zero)
            Name (CUCT, Zero)
            Name (PSEN, Zero)
            Name (SEQN, Zero)
            Name (CTMP, Zero)
            Name (GTMP, Zero)
            Mutex (TMTX, 0)

            OperationRegion (NPCU, SystemIO, 0x5E0, 0x08)
            Field (NPCU, ByteAcc, NoLock, Preserve)
            {
                UDAT, 8,
                UIER, 8,
                UFCR, 8,
                ULCR, 8,
                UMCR, 8,
                ULSR, 8
            }

            Method (_HID, 0, NotSerialized)
            {
                Return ("NVDA0820")
            }

            Name (_UID, "NPCF")

            Method (_STA, 0, NotSerialized)
            {
                Return (0x0F)
            }

            Method (USND, 1, NotSerialized)
            {
                Local0 = Timer
                While (!(ULSR & 0x20))
                {
                    If ((Timer - Local0) >= 50000)
                    {
                        Return (Zero)
                    }

                    Stall (50)
                }

                UDAT = Arg0
                Return (One)
            }

            Method (SNAP, 0, Serialized)
            {
                Acquire (TMTX, 0xFFFF)
                ULCR = 0x83
                UDAT = One
                UIER = Zero
                ULCR = 0x03
                UIER = Zero
                UFCR = 0x07
                SEQN = ((SEQN + One) & 0xFF)
                If (!USND (0xA6))
                {
                    Release (TMTX)
                    Return (Zero)
                }

                If (!USND (SEQN))
                {
                    Release (TMTX)
                    Return (Zero)
                }

                Local0 = Buffer (0x10) {}
                Local1 = Timer
                Local2 = Zero
                Local3 = Zero
                While (Local2 < SizeOf (Local0))
                {
                    If ((Timer - Local1) >= 1500000)
                    {
                        Release (TMTX)
                        Return (Zero)
                    }

                    If (ULSR & One)
                    {
                        Local4 = UDAT
                        Index (Local0, Local2) = Local4
                        Local3 += Local4
                        Increment (Local2)
                    }
                    Else
                    {
                        Sleep (One)
                    }
                }

                Release (TMTX)
                If (((DerefOf (Index (Local0, Zero)) != 0xA5) ||
                    (DerefOf (Index (Local0, One)) != SEQN) ||
                    (Local3 & 0xFF)))
                {
                    Return (Zero)
                }

                Return (Local0)
            }

            Method (UPDT, 1, Serialized)
            {
                Local0 = SNAP ()
                If ((ObjectType (Local0) != 3))
                {
                    Return (Zero)
                }

                CreateByteField (Local0, 0x02, FLAG)
                /* OWNER in FLAG[6:4]; only WINDOWS_OWNED (0) permitted */
                Local1 = ((FLAG >> 0x04) & 0x07)
                If ((Local1 != Zero))
                {
                    Return (Zero)
                }

                If (!(FLAG & 0x04))
                {
                    Return (Zero)
                }

                If ((Arg0 == 0x02))
                {
                    If (!(FLAG & One))
                    {
                        Return (Zero)
                    }

                    CreateWordField (Local0, 0x03, CTGP)
                    CreateWordField (Local0, 0x05, TPPW)
                    CreateWordField (Local0, 0x07, PPAB)
                    CreateWordField (Local0, 0x09, MINW)
                    CreateByteField (Local0, 0x0B, ACDB)
                    CreateByteField (Local0, 0x0C, DCDB)
                    ACBT = CTGP
                    ATPP = TPPW
                    AMAT = PPAB
                    AMIT = MINW
                    DBAC = ACDB
                    DBDC = DCDB
                    PSEN = One
                }
                Else
                {
                    If (!(FLAG & 0x02))
                    {
                        Return (Zero)
                    }

                    CTMP = DerefOf (Index (Local0, 0x0D))
                    GTMP = DerefOf (Index (Local0, 0x0E))
                }

                Return (One)
            }

            Method (_DSM, 4, Serialized)
            {
                If ((Arg0 != ToUUID ("36b49710-2483-11e7-9598-0800200c9a66")))
                {
                    Return (Buffer (One) { 0x00 })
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
                            0x20, 0x03, 0x01, 0x00, 0x24, 0x04, 0x05, 0x01,
                            0x01, 0x01, 0x00, 0x00, 0x00, 0xAC
                        })
                    }
                    Case (0x02)
                    {
                        If ((ObjectType (Arg3) != 3))
                        {
                            Return (0x80000002)
                        }

                        If ((SizeOf (Arg3) < 0x17))
                        {
                            Return (0x80000002)
                        }

                        If (!UPDT (0x02))
                        {
                            Return (0x80000002)
                        }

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
                        CreateField (Arg3, 0x28, 0x02, NIGS)
                        If ((ToInteger (NIGS) == Zero))
                        {
                            TGPA = ACBT
                            TGPD = DCBT
                            PC01 = Zero
                            PC02 = (DBAC | (DBDC << One))
                            TPPA = ATPP
                            TPPD = DTPP
                            MAGA = AMAT
                            MIGA = AMIT
                        }

                        If ((ToInteger (NIGS) == One))
                        {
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
                        /* Phase C: no live temp backend yet. */
                        Return (0x80000002)
                    }
                    Case (0x06)
                    {
                        /* Block OEM SystemIO / processor Notify path. */
                        Return (0x80000002)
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
                        /* Do not forward EC SDCT. */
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
