// Build on macOS with clang -O2 -dynamiclib -framework CoreGraphics -framework CoreFoundation.
#include <CoreGraphics/CoreGraphics.h>
#include <libproc.h>
#include <sys/resource.h>
#include <stdint.h>

int counters(int pid, uint64_t *v) {
    struct rusage_info_v6 r = {0};
    if (proc_pid_rusage(pid, RUSAGE_INFO_V6, (rusage_info_t *)&r)) return 0;
    v[0] = r.ri_user_time + r.ri_system_time;
    v[1] = r.ri_energy_nj;
    v[2] = r.ri_phys_footprint;
    v[3] = r.ri_lifetime_max_phys_footprint;
    v[4] = r.ri_instructions;
    return 1;
}

static int number(CFDictionaryRef info, CFStringRef key) {
    int x = -1;
    CFNumberRef n = CFDictionaryGetValue(info, key);
    if (n) CFNumberGetValue(n, kCFNumberIntType, &x);
    return x;
}

// No screenshots. Read only our child process's main window dimensions.
int visible(int pid, double *wh) {
    CFArrayRef list = CGWindowListCopyWindowInfo(kCGWindowListOptionOnScreenOnly,
                                                 kCGNullWindowID);
    if (!list) return 0;
    int found = 0;
    for (CFIndex i = 0; i < CFArrayGetCount(list); ++i) {
        CFDictionaryRef win = CFArrayGetValueAtIndex(list, i);
        if (number(win, kCGWindowOwnerPID) != pid || number(win,kCGWindowLayer) != 0) continue;
        CGRect rect;
        if (CGRectMakeWithDictionaryRepresentation(CFDictionaryGetValue(win, kCGWindowBounds), &rect)
                && rect.size.width >= 900 && rect.size.height >= 500) {
            wh[0] = rect.size.width;
            wh[1] = rect.size.height;
            found = 1;
            break;
        }
    }
    CFRelease(list);
    return found;
}

#include <mach/mach_time.h>
double tick_ns(void) {
    mach_timebase_info_data_t info;
    mach_timebase_info(&info);
    return (double)info.numer / info.denom;
}
