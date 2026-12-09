#define _GNU_SOURCE
#include <stdio.h>
#include <errno.h>
#include <string.h>
#include <unistd.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <netinet/in.h>
#include <pthread.h>
#include <sys/mman.h>
#include <sched.h>
static void r(const char*n,long v){ printf("%-34s %s\n",n,v<0?strerror(errno):"ok"); }
static void*th(void*a){return a;}
int main(void){
  setvbuf(stdout,0,_IOLBF,0);
  int s=socket(AF_INET,SOCK_STREAM,0); r("socket(AF_INET,STREAM)",s);
  s=socket(AF_INET,SOCK_DGRAM,0); r("socket(AF_INET,DGRAM)",s);
  s=socket(AF_INET6,SOCK_STREAM,0); r("socket(AF_INET6,STREAM)",s);
  s=socket(AF_UNIX,SOCK_STREAM,0); r("socket(AF_UNIX,STREAM)",s);
  int sv[2]; r("socketpair(AF_UNIX,STREAM)",socketpair(AF_UNIX,SOCK_STREAM,0,sv));
  if(sv[0]>=0){ r("write on socketpair",write(sv[0],"hi",2)); char b[4]; r("read on socketpair",read(sv[1],b,2)); }
  int p[2]; r("pipe",pipe(p));
  pthread_t t; r("pthread_create",pthread_create(&t,0,th,0)?(errno=EAGAIN,-1):0); pthread_join(t,0);
  pid_t f=fork(); if(f==0) _exit(7); r("fork",f);
  if(f>0){ int st; r("waitpid",waitpid(f,&st,0)); printf("%-34s %d\n","child exit status",WIFEXITED(st)?WEXITSTATUS(st):-1); }
  void*m=mmap(0,4096,PROT_READ|PROT_WRITE,MAP_SHARED|MAP_ANONYMOUS,-1,0); r("mmap shared anon",m==MAP_FAILED?-1:0);
  printf("%-34s %ld\n","sysconf online cpus",sysconf(_SC_NPROCESSORS_ONLN));
  return 0; }
