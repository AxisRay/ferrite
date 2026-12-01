/* RM-08 (ferrite_core::model): the stock bootloader owns 0x08000000-0x08003FFF (16 KB, with its USB stack) and
 * starts the app at 0x08004000; the app runs to the end of the chip's 1024 KB: 1,008 KB. Whether the RM-08 keeps a
 * marker sector at the top as the RT-950 does is not known yet (~/Code/rm08/FINDINGS.md). */
MEMORY
{
  FLASH : ORIGIN = 0x08004000, LENGTH = 1008K
  RAM   : ORIGIN = 0x20000000, LENGTH = 96K
}
