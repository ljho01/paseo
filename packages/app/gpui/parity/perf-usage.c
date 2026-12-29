// What a process has used so far, without attaching to it: perf-usage <pid> ...
#include <libproc.h>
#include <mach/mach_time.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

int main(int count, char **pids) {
  mach_timebase_info_data_t base;
  mach_timebase_info(&base);
  for (int index = 1; index < count; index++) {
    struct rusage_info_v6 usage;
    int pid = atoi(pids[index]);
    if (proc_pid_rusage(pid, RUSAGE_INFO_V6, (rusage_info_t *)&usage)) continue;
    uint64_t ticks = usage.ri_user_time + usage.ri_system_time;
    printf("{\"pid\":%d,\"cpuMs\":%.3f,\"instructions\":%llu,\"energyMj\":%.3f,\"wakeups\":%llu,\"bytes\":%llu}\n",
           pid, (double)ticks * base.numer / base.denom / 1e6, usage.ri_instructions,
           (double)usage.ri_energy_nj / 1e6,
           usage.ri_pkg_idle_wkups + usage.ri_interrupt_wkups, usage.ri_phys_footprint);
  }
  return 0;
}
