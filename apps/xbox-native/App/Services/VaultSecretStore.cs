using System;
using Tachyon.Core;
using Windows.Security.Credentials;

namespace Tachyon.XboxNative.Services
{
    /// <summary>The sign-in token, kept in the Windows password vault rather than in plain settings.</summary>
    public sealed class VaultSecretStore : IKeyValueStore
    {
        const string Resource = "Tachyon";
        readonly PasswordVault vault = new PasswordVault();

        public string Get(string key)
        {
            try
            {
                var c = vault.Retrieve(Resource, key);
                c.RetrievePassword();
                return c.Password;
            }
            catch (Exception)
            {
                return null; // the vault throws when there is no such entry
            }
        }

        public void Set(string key, string value)
        {
            Remove(key);
            if (!string.IsNullOrEmpty(value)) vault.Add(new PasswordCredential(Resource, key, value));
        }

        public void Remove(string key)
        {
            try { vault.Remove(vault.Retrieve(Resource, key)); }
            catch (Exception) { /* nothing stored */ }
        }
    }
}
