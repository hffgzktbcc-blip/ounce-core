"""Ground-state energy of H2 (STO-3G) from the integrals OpenFermion ships. Runs in the guest.

rerun.sh puts the hash-pinned wheels in the site/ directory beside this file and runs it.

Pass mark, committed before the first run
-----------------------------------------
Published value: J. Du, N. Xu, X. Peng, P. Wang, S. Wu, D. Lu, "Implementation of a
Quantum-simulation Algorithm of Calculating Molecular Ground-state Energy on an NMR Quantum
Computer", arXiv:0907.3642v2, the matrix in Eq. (1) and the line under it: H2 in the minimal
STO-3G basis, nucleus distance 1.4 a.u., electron energy only, theoretical eigenvalue
-1.8516 a.u.

Compared quantity: the TOTAL energy, published electron energy plus the proton-proton term
1/1.4 Ha (-1.137314 Ha). Tolerance 1e-4 Ha: 5e-5 is half a unit of the last printed digit, and
the rest allows for the shipped data file being at 0.7414 angstrom = 1.40104 a0, not 1.4 a0.
The total is compared because it is nearly flat there; the electron-only energy is not.
The ground state must also hold 2 electrons.
"""

import hashlib
import os
import platform
import sys

SITE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "site")
sys.path.insert(0, SITE)

import h5py
import numpy as np
import openfermion
import scipy
from openfermion import (FermionOperator, MolecularData, get_fermion_operator,
                         get_sparse_operator, jordan_wigner)

PUBLISHED_ELECTRONIC = -1.8516
PUBLISHED_R_A0 = 1.4
EXPECTED_TOTAL = PUBLISHED_ELECTRONIC + 1.0 / PUBLISHED_R_A0
TOLERANCE = 1e-4
DATA = os.path.join(SITE, "openfermion/testing/data/H2_sto-3g_singlet_0.7414.hdf5")
DATA_SHA256 = "16a524893cc91d31cb4b017615e5628f148f0af415d974f081ecd9813a95bcfd"


def main():
    print("python", platform.python_version(), "numpy", np.__version__, "scipy", scipy.__version__,
          "h5py", h5py.__version__, "hdf5", h5py.version.hdf5_version,
          "openfermion", openfermion.__version__)
    with open(DATA, "rb") as f:
        digest = hashlib.sha256(f.read()).hexdigest()
    print("data file", DATA.rsplit("/", 1)[1], "sha256", digest)
    if digest != DATA_SHA256:
        sys.exit("data file hash mismatch")

    molecule = MolecularData(filename=DATA)
    (_, first), (_, second) = molecule.geometry
    distance = float(np.linalg.norm(np.asarray(second, float) - np.asarray(first, float)))
    repulsion = float(molecule.nuclear_repulsion)
    print("basis", molecule.basis, "distance_angstrom", repr(distance))
    print("nuclear_repulsion_Ha", repr(repulsion))

    qubit_hamiltonian = jordan_wigner(get_fermion_operator(molecule.get_molecular_hamiltonian()))
    qubits = molecule.n_qubits
    print("qubits", qubits, "pauli_terms", len(qubit_hamiltonian.terms))
    for term, coefficient in sorted(qubit_hamiltonian.terms.items()):
        value = complex(coefficient)
        name = " ".join(f"{pauli}{index}" for index, pauli in term) or "I"
        print(f"  term {name}: {value.real!r} {value.imag!r}")

    matrix = get_sparse_operator(qubit_hamiltonian, n_qubits=qubits).toarray()
    if not np.allclose(matrix, matrix.conj().T, rtol=0, atol=1e-12):
        sys.exit("Hamiltonian is not Hermitian")
    values, vectors = np.linalg.eigh(matrix)
    for i, value in enumerate(values):
        print(f"  eigenvalue {i}: {float(value)!r}")

    count = FermionOperator()
    for i in range(qubits):
        count += FermionOperator(((i, 1), (i, 0)))
    number = get_sparse_operator(jordan_wigner(count), n_qubits=qubits).toarray()
    ground = vectors[:, 0]
    electrons = float(np.vdot(ground, number @ ground).real)
    energy = float(values[0])
    difference = energy - EXPECTED_TOTAL

    print("electrons_in_ground_state", repr(electrons))
    print("ground_total_energy_Ha", repr(energy))
    print("ground_electron_energy_Ha", repr(energy - repulsion))
    print("information only, fci_energy stored in the data file", repr(float(molecule.fci_energy)))
    print("published_electron_energy_Ha", PUBLISHED_ELECTRONIC, "at distance_a0", PUBLISHED_R_A0)
    print("expected_total_Ha", repr(EXPECTED_TOTAL))
    print("difference_Ha", repr(difference), "tolerance_Ha", TOLERANCE)
    passed = abs(difference) <= TOLERANCE and abs(electrons - 2.0) < 1e-8
    print("SCIENCE CHECK:", "PASS" if passed else "FAIL")
    return 0 if passed else 1


sys.exit(main())
