/* Writes to the file in its first argument, using only 32-bit system calls. */
static int call(int number, int a, int b, int c) {
  int result;
  __asm__ volatile("int $0x80" : "=a"(result) : "a"(number), "b"(a), "c"(b), "d"(c) : "memory");
  return result;
}

__attribute__((used)) static void run(int *stack) {
  int file = call(5 /* open */, stack[2], 0101 /* O_CREAT | O_WRONLY */, 0644);
  int written = call(4 /* write */, file, (int)"32-bit\n", 7);
  call(1 /* exit */, written != 7, 0, 0);
}

__asm__(".globl _start\n_start: mov %esp, %eax\n push %eax\n call run\n");
