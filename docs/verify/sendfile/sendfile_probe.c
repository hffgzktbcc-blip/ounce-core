#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/sendfile.h>
#include <unistd.h>
static int mk(const char*p,int fl){return open(p,fl|O_CREAT,0600);}
int main(void){
  const char*pl="0123456789abcdef"; char b[40];
  int a=mk("/tmp/sfa",O_RDWR),o=mk("/tmp/sfo",O_RDWR);
  write(a,pl,16);
  // 1: explicit offset, count past end
  off_t off=4; ssize_t r=sendfile(o,a,&off,100);
  printf("1 explicit offset: ret=%zd err=%d offset_after=%ld\n",r,r<0?errno:0,(long)off);
  memset(b,0,40); lseek(o,0,SEEK_SET); read(o,b,39); printf("1 out file holds \"%s\"\n",b);
  printf("1 in position unchanged: %ld\n",(long)lseek(a,0,SEEK_CUR));
  // 2: NULL offset uses and advances both positions
  lseek(a,2,SEEK_SET); lseek(o,0,SEEK_END);
  r=sendfile(o,a,NULL,5); printf("2 null offset: ret=%zd in_pos=%ld out_pos=%ld\n",r,(long)lseek(a,0,SEEK_CUR),(long)lseek(o,0,SEEK_CUR));
  // 3: same file in and out overlapping
  int s=mk("/tmp/sfs",O_RDWR); write(s,pl,16); off=0; lseek(s,2,SEEK_SET);
  errno=0; r=sendfile(s,s,&off,6); printf("3 same file overlap: ret=%zd err=%d\n",r,r<0?errno:0);
  // 4: out opened O_APPEND
  int ap=mk("/tmp/sfp",O_RDWR|O_APPEND); off=0; errno=0; r=sendfile(ap,a,&off,3); printf("4 append out: ret=%zd err=%d\n",r,r<0?errno:0);
  // 5: out read-only, in write-only
  int ro=open("/tmp/sfa",O_RDONLY); off=0; errno=0; r=sendfile(ro,a,&off,3); printf("5 out read-only: ret=%zd err=%d\n",r,r<0?errno:0);
  int wo=open("/tmp/sfa",O_WRONLY); errno=0; r=sendfile(o,wo,&off,3); printf("5 in write-only: ret=%zd err=%d\n",r,r<0?errno:0);
  // 6: bad fds, directory in, pipe out, pipe in
  errno=0; r=sendfile(o,99,&off,3); printf("6 bad in fd: ret=%zd err=%d\n",r,r<0?errno:0);
  errno=0; r=sendfile(99,a,&off,3); printf("6 bad out fd: ret=%zd err=%d\n",r,r<0?errno:0);
  int d=open("/tmp",O_RDONLY); errno=0; r=sendfile(o,d,&off,3); printf("6 directory in: ret=%zd err=%d\n",r,r<0?errno:0);
  int p[2]; pipe(p); errno=0; r=sendfile(p[1],a,&off,3); printf("6 pipe out: ret=%zd err=%d\n",r,r<0?errno:0);
  write(p[1],"xyz",3); errno=0; r=sendfile(o,p[0],NULL,3); printf("6 pipe in: ret=%zd err=%d\n",r,r<0?errno:0);
  // 7: offset past end, count 0, negative offset
  off=100; errno=0; r=sendfile(o,a,&off,3); printf("7 offset past end: ret=%zd err=%d offset_after=%ld\n",r,r<0?errno:0,(long)off);
  off=0; errno=0; r=sendfile(o,a,&off,0); printf("7 count zero: ret=%zd err=%d\n",r,r<0?errno:0);
  off=-1; errno=0; r=sendfile(o,a,&off,3); printf("7 negative offset: ret=%zd err=%d\n",r,r<0?errno:0);
  return 0;}
