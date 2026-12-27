## Android Rust fork maintained by yavasilek

This fork stores server settings and credentials in the app's private preferences.
Exported JSON files contain passwords in plain text. Only export them to a trusted location.
The optional local log and the list of installed applications used for routing stay on the device.

From 1.10.5, automatic update checks are enabled by default. Disable them in
**Settings → Updates → Automatic updates**. Automatic and manual checks contact
`api.github.com` over HTTPS. Downloads use `raw.githubusercontent.com`.
GitHub receives the connection IP address, app version and requested file names.
The updater does not send VPN credentials, profiles, installed app lists or logs.
See the [GitHub Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).
The system package installer receives a verified APK when you choose to install it
or enable automatic installation on supported Android versions.

From 1.10.8, **Settings → Home → Show public IP** is enabled by default.
When Home shows connection details and the VPN has a default route, the app
requests the public IP from [ipify](https://www.ipify.org/) over HTTPS using
the VPN network (`api.ipify.org` for IPv4 or `api6.ipify.org` for IPv6).
The service sees the VPN exit address and standard HTTP request headers.
No profiles, credentials, traffic counters or logs are sent to ipify.
The result is kept in memory for the current connection. A failed request may
be retried once after 30 seconds while the details are visible. Turn off
**Show public IP** to prevent requests and keep local traffic statistics.
The app calculates session duration, upload and download rates and byte totals
on the device and does not retain a history of these measurements.

The policy below is preserved for the original upstream application.

## Privacy Policy
KOBAYASHI Ittoku built the Open SSTP Client app as an Open Source app. This SERVICE is provided by
KOBAYASHI Ittoku at no cost and is intended for use as is. You are also highly encouraged to read
[this app's license](https://github.com/kittoku/Open-SSTP-Client/blob/main/LICENSE) as well as this policy.

This page is used to inform visitors regarding my policies with the collection, use, and disclosure
of Personal Information if anyone decided to use my Service.

If you choose to use my Service, then you agree to the collection and use of information in relation
to this policy. The Personal Information that I collect is used for providing and improving the Service.
I will not use or share your information with anyone except as described in this Privacy Policy.


## Information Collection and Use
For a better experience, while using my Service, I may require you to provide us with certain
personally identifiable information. The information that I request will be retained on your device
and is not collected by me in any way.

The app does use third-party services that may collect information used to identify you.

Link to the privacy policy of third-party service providers used by the app

* [Google Play Services](https://www.google.com/policies/privacy/)


## Log Data
I want to inform you that whenever you use my Service, in a case of an error in the app I collect
data and information (through third-party products) on your phone called Log Data.
This Log Data may include information such as your device Internet Protocol (“IP”) address,
device name, operating system version, the configuration of the app when utilizing my Service,
the time and date of your use of the Service, and other statistics.


## Cookies
Cookies are files with a small amount of data that are commonly used as anonymous unique identifiers.
These are sent to your browser from the websites that you visit and are stored on your device's internal memory.

This Service does not use these “cookies” explicitly. However, the app may use third-party code and
libraries that use “cookies” to collect information and improve their services.
You have the option to either accept or refuse these cookies and know when a cookie is being sent to your device.
If you choose to refuse these cookies, you may not be able to use some portions of this Service.


## Service Providers
I may employ third-party companies and individuals due to the following reasons:

* To facilitate my Service;
* To provide the Service on my behalf;
* To perform Service-related services; or
* To assist us in analyzing how my Service is used.

I want to inform users of this Service that these third parties have access to their Personal Information.
The reason is to perform the tasks assigned to them on my behalf.
However, they are obligated not to disclose or use the information for any other purpose.


## Security
I value your trust in providing us your Personal Information, thus we are striving to use
commercially acceptable means of protecting it. 
But remember that no method of transmission over the internet, or method of electronic storage is
100% secure and reliable, and I cannot guarantee its absolute security.


## Links to Other Sites
This Service may contain links to other sites. If you click on a third-party link,
you will be directed to that site. Note that these external sites are not operated by me.
Therefore, I strongly advise you to review the Privacy Policy of these websites.
I have no control over and assume no responsibility for the content, privacy policies, or practices
of any third-party sites or services.


## Changes to This Privacy Policy
I may update my Privacy Policy from time to time. Thus, you are advised to review this page
periodically for any changes. I will notify you of any changes by posting the new Privacy Policy
on this page.

This policy is effective as of 2022-08-04


## Contact Me
If you have any questions or suggestions about my Privacy Policy,
please visit [the project's page](https://github.com/kittoku/Open-SSTP-Client) and file an issue.


## Notice
This privacy policy page was created at [privacypolicytemplate.net](https://privacypolicytemplate.net),
modified/generated by [App Privacy Policy Generator](https://app-privacy-policy-generator.nisrulz.com/)
and revised by KOBAYASHI Ittoku.
