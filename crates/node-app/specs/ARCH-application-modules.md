# ARCH-application-modules: Application dispatch and module ownership

`NodeApp` interprets blocks delivered by the
[node's finality interface](../../../specs/ARCH-bfte.md). It owns module
composition and application progress; the
[core consensus](../../consensus/specs/ARCH-consensus.md) owns protocol
transitions, not module execution.

## Composition and dispatch

The consensus-control module is initialized first. Its persisted module
configurations determine which module instances the application creates or
reuses. Its effects also connect agreed peer/configuration changes to
scheduled core consensus parameters.

The application dispatches peer consensus items and transaction inputs and
outputs to the addressed module instance. It collects effects tagged by
module kind and passes them to every active module for interpretation.
Effects are application-level data, not a direct module-to-module call.

`SharedModules` gives the application the owning view of module instances.
The node receives a weak view for operations such as collecting proposals
and serving requests; it does not independently own module composition.
`IModule` and `IModuleInit` define the execution and construction interfaces.

## Database boundary

Each module receives a `ModuleDatabase` and module-scoped transaction
contexts. Table names are prefixed by module ID within the shared database.
This is logical storage namespacing, not process or security isolation.

Consensus-item dispatch, resulting effect processing, and the successful
item's application-position update participate in the enclosing write
transaction. Module code therefore uses the supplied transaction context
instead of opening an independent transaction for that work. Module
initialization and local background activity have separate lifecycle paths;
the item transaction is not a claim that all module activity is atomic.

The [module README](../../module/README.md) and
[database README](../../db/README.md) retain crate-level introductions.
[CONVENTIONS.md](../../../CONVENTIONS.md) retains module version-table and
other implementation conventions.
