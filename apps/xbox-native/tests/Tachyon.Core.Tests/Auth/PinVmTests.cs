using System;
using System.Collections.Generic;
using System.Threading.Tasks;
using Tachyon.Core;
using Xunit;

namespace Tachyon.Core.Tests
{
    public class PinVmTests
    {
        readonly LoginResponse res = TachyonJson.Deserialize<LoginResponse>(Fixture.Read("profile_login.json"));
        readonly List<(string id, string pin)> calls = new List<(string, string)>();
        readonly List<(string token, string profile)> stored = new List<(string, string)>();
        Exception failWith;

        Profile Locked => res.Profiles[0];
        Profile Open => res.Profiles[1];

        PinVm Vm() => new PinVm(
            (id, pin) => { calls.Add((id, pin)); if (failWith != null) throw failWith; return Task.FromResult(res); },
            (r, p) => stored.Add((r.Token, p.Id)));

        static void Type(PinVm vm, string s) { foreach (var c in s) vm.Digit(c); }

        [Fact]
        public async Task A_profile_without_a_pin_switches_at_once()
        {
            var vm = Vm();
            await vm.PickAsync(Open);
            Assert.Equal(("p2", (string)null), calls[0]);
            Assert.Equal(("tok.p2", "p2"), stored[0]); // the profile-bound token replaces the stored one
            Assert.True(vm.Done);
        }

        [Fact]
        public async Task A_pin_is_collected_digit_by_digit_then_sent()
        {
            var vm = Vm();
            await vm.PickAsync(Locked);
            Assert.Same(Locked, vm.Target);
            Assert.Empty(calls);
            Assert.False(vm.Done);
            Type(vm, "12a3"); // letters are ignored
            Assert.Equal("123", vm.Digits);
            Assert.False(vm.CanSubmit);
            await vm.SubmitAsync();
            Assert.Empty(calls); // too short
            vm.Digit('4');
            Assert.True(vm.CanSubmit);
            vm.Backspace(); vm.Digit('4');
            await vm.SubmitAsync();
            Assert.Equal(("p1", "1234"), calls[0]);
            Assert.True(vm.Done);
            Assert.Null(vm.Error);
            Assert.Equal(("tok.p2", "p1"), stored[0]);
        }

        [Fact]
        public async Task A_pin_is_at_most_eight_digits()
        {
            var vm = Vm();
            await vm.PickAsync(Locked);
            Type(vm, "1234567890");
            Assert.Equal("12345678", vm.Digits);
        }

        [Fact]
        public async Task A_wrong_pin_shows_an_error_clears_the_digits_and_stays_on_the_keypad()
        {
            failWith = new ApiException(403, "forbidden", "wrong pin");
            var vm = Vm();
            await vm.PickAsync(Locked);
            Type(vm, "0000");
            await vm.SubmitAsync();
            Assert.False(vm.Done);
            Assert.Equal("", vm.Digits);
            Assert.Equal("Wrong PIN, try again", vm.Error);
            Assert.Empty(stored);
            Assert.Same(Locked, vm.Target);
            failWith = null;
            Type(vm, "1234");
            await vm.SubmitAsync();
            Assert.True(vm.Done);
            Assert.Null(vm.Error);
        }

        [Fact]
        public async Task The_wrong_pin_code_says_wrong_pin()
        {
            failWith = new ApiException(403, "wrong_pin", "wrong PIN");
            var vm = Vm();
            await vm.PickAsync(Locked);
            Type(vm, "0000");
            await vm.SubmitAsync();
            Assert.Equal("Wrong PIN, try again", vm.Error);
        }

        [Fact]
        public async Task Another_refusal_shows_the_servers_own_message_not_wrong_pin()
        {
            failWith = new ApiException(403, "forbidden", "this account is look-only");
            var vm = Vm();
            await vm.PickAsync(Open);
            Assert.Equal("This account is look-only", vm.Error);
            Assert.Null(vm.Target);
        }

        [Fact]
        public async Task A_missing_pin_is_said_plainly()
        {
            failWith = new ApiException(403, "pin_required", "this profile needs its PIN");
            var vm = Vm();
            await vm.PickAsync(Locked);
            Type(vm, "1234");
            await vm.SubmitAsync();
            Assert.Equal("This profile needs its PIN", vm.Error);
        }

        [Fact]
        public async Task Network_trouble_is_friendly_and_cancel_goes_back()
        {
            failWith = new System.Net.Http.HttpRequestException("down");
            var vm = Vm();
            await vm.PickAsync(Open);
            Assert.Equal("Can't reach the server.", vm.Error);
            Assert.Null(vm.Target); // a pick without a pin falls back to the picker
            await vm.PickAsync(Locked);
            vm.Digit('1');
            vm.Cancel();
            Assert.Null(vm.Target);
            Assert.Equal("", vm.Digits);
        }
    }
}
